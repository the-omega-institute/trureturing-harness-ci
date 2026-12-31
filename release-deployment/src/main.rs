//! Record protected deployments and reconcile stalled Release uploads.
mod api;
mod history;
mod policy;
#[cfg(test)]
mod tests;
mod upload_api;
mod uploads;

use api::{Api, Gh};
use policy::{Action, Attempt, Fault, Generation, Publisher, Workflow};
use serde_json::{Value, json};
use std::env;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const REPO: &str = "repos/the-omega-institute/trureturing";

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("usage: trureturing-release-deployment start|finish|clear-stalled-uploads --apply")]
    Usage,
    #[error("release upload recovery: {0}")]
    Upload(&'static str),
    #[error("release upload recovery: gh api {method} {path} failed ({detail})")]
    UploadRequest {
        method: &'static str,
        path: String,
        detail: String,
    },
    #[error("release upload recovery: asset {0} still exists after DELETE")]
    AssetPresent(u64),
    #[error("expected a protected release publisher, valid run identity and pinned source")]
    Publisher,
    #[error("invalid RELEASE_JOBS for this publisher")]
    Jobs,
    #[error("inconsistent release deployment history or source")]
    Conflict,
    #[error("unexpected GitHub deployment response")]
    Protocol,
    #[error("invalid GitHub rate limit headers")]
    InvalidLimit,
    #[error("gh transport failed")]
    Transport(#[from] std::io::Error),
    #[error("GitHub API request failed (HTTP {code})")]
    Api {
        code: u16,
        fault: Fault,
        after: Option<u64>,
        reset: u64,
    },
    #[error("deployment creation remains unconfirmed")]
    Unconfirmed,
}

type Result<T> = std::result::Result<T, Error>;

impl Error {
    fn retry(&self, round: u8, elapsed: Duration) -> Option<u64> {
        let (fault, after, reset) = match self {
            Self::Api {
                fault,
                after,
                reset,
                ..
            } => (*fault, *after, *reset),
            Self::Unconfirmed => (Fault::Transient, None, 0),
            _ => return None,
        };
        policy::retry(
            fault,
            round,
            elapsed.as_millis().try_into().ok()?,
            after,
            reset,
        )
    }
}

fn conclusion(owner: Workflow, jobs: &Value) -> Result<&'static str> {
    let result = |name: &str| {
        jobs[name]["result"]
            .as_str()
            .and_then(policy::job)
            .ok_or(Error::Jobs)
    };
    let pin = result("pin")?;
    Ok(match owner {
        Workflow::Cache => policy::cache_result(
            pin,
            result("plan")?,
            result("prepare")?,
            result("coordinate")?,
            result("finish")?,
        ),
        Workflow::Truth => {
            let older = match jobs["pin"]["outputs"].get("older") {
                None => false,
                Some(value) => !value.as_str().ok_or(Error::Jobs)?.is_empty(),
            };
            policy::truth_result(
                pin,
                older,
                result("older-build")?,
                result("older-publish")?,
                result("build")?,
                result("publish")?,
            )
        }
    })
}

fn started_this_attempt(jobs: &Value, current: u64) -> Result<bool> {
    let marker = match jobs["pin"].get("outputs") {
        None => "",
        Some(outputs) => match outputs
            .as_object()
            .ok_or(Error::Jobs)?
            .get("deployment_attempt")
        {
            None => "",
            Some(value) => value.as_str().ok_or(Error::Jobs)?,
        },
    };
    policy::finish_guard(current, marker.as_bytes()).ok_or(Error::Jobs)
}

struct Release<'a> {
    publisher: Publisher<'a>,
    owner: Workflow,
    conclusion: &'static str,
    started_this_attempt: bool,
}

impl Release<'_> {
    fn environment(&self) -> &'static str {
        match self.owner {
            Workflow::Cache => "cache-release",
            Workflow::Truth => "truth-release",
        }
    }

    fn create(
        &self,
        api: &mut impl Api,
        key: Attempt,
        source: &str,
        generation: Option<Generation>,
    ) -> Result<u64> {
        let description = policy::description(self.owner, generation);
        let payload = json!({"workflow_run_id": key.run, "run_attempt": key.number});
        let input = json!({
            "ref": source, "environment": self.environment(), "auto_merge": false,
            "required_contexts": [], "description": description, "payload": payload,
        });
        let response = api.call(&format!("{REPO}/deployments"), Some(&input))?.body;
        let id = response["id"].as_u64().ok_or(Error::Protocol)?;
        if !policy::accepted(id, source, response["sha"].as_str().ok_or(Error::Protocol)?)
            || response.get("payload").is_some_and(|echo| echo != &payload)
        {
            return Err(Error::Protocol);
        }
        Ok(id)
    }

    fn status(
        &self,
        api: &mut impl Api,
        key: Attempt,
        id: u64,
        latest: &str,
        result: &str,
    ) -> Result<()> {
        let Some(state) = policy::status(latest, result) else {
            return Ok(());
        };
        let p = &self.publisher;
        let log_url = format!(
            "{}/{}/actions/runs/{}/attempts/{}",
            p.server, p.repository, key.run, key.number
        );
        let description = if result.is_empty() {
            format!("{} in progress", p.name)
        } else {
            format!("{} finished ({result})", p.name)
        };
        api.call(&format!("{REPO}/deployments/{id}/statuses"), Some(&json!({
            "state": state, "log_url": log_url, "description": description, "auto_inactive": false
        })))?;
        Ok(())
    }

    fn record(&self, api: &mut impl Api, create_blocked: &mut bool) -> Result<()> {
        let runs = self.list(api)?;
        let key = self.publisher.current;
        let source = self.publisher.source;
        let history = runs.get(&key.run);
        let pinned = history.map_or(source, |h| &h.source);
        let row = history.and_then(|h| h.deployment(key.number));
        let response = match policy::resolve(source, pinned, row, *create_blocked) {
            Action::Conflict => return Err(Error::Conflict),
            Action::Use(id) => Ok(id),
            Action::Reread => return Err(Error::Unconfirmed),
            Action::Create => self.create(api, key, source, history.map(|h| h.generation)),
        };
        let fault = match &response {
            Err(Error::Api { fault, .. }) => *fault,
            _ => Fault::Permanent,
        };
        *create_blocked = policy::block_create(response.is_ok(), fault);
        let id = response?;
        let statuses = api
            .call(
                &format!("{REPO}/deployments/{id}/statuses?per_page=1"),
                None,
            )?
            .body;
        let latest = match statuses.as_array().ok_or(Error::Protocol)?.first() {
            Some(status) => status["state"].as_str().ok_or(Error::Protocol)?,
            None => "",
        };
        self.status(api, key, id, latest, self.conclusion)?;
        if self.conclusion.is_empty()
            && let Err(error) = self.recover(api, &runs)
        {
            eprintln!(
                "Previous deployment status recovery deferred to the next activation: {error}"
            );
        }
        Ok(())
    }

    fn track(&self, api: &mut impl Api, sleep: impl Fn(Duration)) -> Result<()> {
        let start = Instant::now();
        let mut create_blocked = self.started_this_attempt;
        let mut round = 0;
        loop {
            let Err(error) = self.record(api, &mut create_blocked) else {
                return Ok(());
            };
            let Some(seconds) = error.retry(round, start.elapsed()) else {
                return Err(error);
            };
            eprintln!("Retrying GitHub deployment tracking in {seconds} seconds");
            sleep(Duration::from_secs(seconds));
            round += 1;
        }
    }
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let finish = match (
        args.next().as_deref().and_then(|arg| arg.to_str()),
        args.next(),
    ) {
        (Some("start"), None) => false,
        (Some("finish"), None) => true,
        (Some("clear-stalled-uploads"), Some(apply))
            if apply == "--apply" && args.next().is_none() =>
        {
            return uploads::run();
        }
        _ => return Err(Error::Usage),
    };
    let read = |name| env::var(name).map_err(|_| Error::Publisher);
    let id = |name| read(name)?.parse().map_err(|_| Error::Publisher);
    let publisher = Publisher {
        repository: &read("GITHUB_REPOSITORY")?,
        name: &read("GITHUB_WORKFLOW")?,
        workflow_ref: &read("GITHUB_WORKFLOW_REF")?,
        protected: &read("GITHUB_REF_PROTECTED")?,
        git_ref: &read("GITHUB_REF")?,
        event: &read("GITHUB_EVENT_NAME")?,
        current: Attempt {
            run: id("GITHUB_RUN_ID")?,
            number: id("GITHUB_RUN_ATTEMPT")?,
        },
        server: &read("GITHUB_SERVER_URL")?,
        source: &read("RELEASE_SOURCE")?,
    };
    let owner = policy::admit(&publisher).ok_or(Error::Publisher)?;
    let (conclusion, started_this_attempt) = if finish {
        let input = env::var("RELEASE_JOBS").map_err(|_| Error::Jobs)?;
        let jobs = serde_json::from_str(&input).map_err(|_| Error::Jobs)?;
        (
            conclusion(owner, &jobs)?,
            started_this_attempt(&jobs, publisher.current.number)?,
        )
    } else {
        ("", false)
    };
    Release {
        publisher,
        owner,
        conclusion,
        started_this_attempt,
    }
    .track(&mut Gh, std::thread::sleep)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("trureturing-release-deployment: {error}");
            ExitCode::FAILURE
        }
    }
}
