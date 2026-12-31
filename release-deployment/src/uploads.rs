//! Clear interrupted Actions uploads after a complete inventory and an identity reread.
use crate::policy::{self, CleanupConfig, CleanupContext, Reservation};
use crate::{Error, Result, upload_api};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[cfg(test)]
mod tests;

const RELEASES: &str = "
query($owner:String!, $repo:String!, $endCursor:String) {
  repository(owner:$owner, name:$repo) {
    releases(first:100, after:$endCursor, orderBy:{field:CREATED_AT,direction:ASC}) {
      nodes { databaseId updatedAt }
      pageInfo { hasNextPage endCursor }
    }
  }
}
";

struct CleanupTarget {
    owner: String,
    repo: String,
}

fn cleanup_target(read: impl Fn(&str) -> String) -> Result<CleanupTarget> {
    // The protected workflow supplies the expected identity independently.
    let repository = read("RELEASE_UPLOAD_REPOSITORY");
    let (owner, repo) = repository.split_once('/').ok_or(Error::Upload(
        "RELEASE_UPLOAD_REPOSITORY must be owner/repo",
    ))?;
    if !policy::cleanup_allowed(
        &CleanupConfig {
            owner,
            repo,
            git_ref: &read("RELEASE_UPLOAD_REF"),
            workflow: &read("RELEASE_UPLOAD_WORKFLOW"),
            job: &read("RELEASE_UPLOAD_JOB"),
        },
        &CleanupContext {
            repository: &read("GITHUB_REPOSITORY"),
            server: &read("GITHUB_SERVER_URL"),
            git_ref: &read("GITHUB_REF"),
            protected: &read("GITHUB_REF_PROTECTED"),
            event: &read("GITHUB_EVENT_NAME"),
            workflow_ref: &read("GITHUB_WORKFLOW_REF"),
            job: &read("GITHUB_JOB"),
        },
    ) {
        return Err(Error::Upload(
            "expected the configured scheduled release upload job on a protected GitHub branch",
        ));
    }
    Ok(CleanupTarget {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
    })
}

pub fn run() -> Result<()> {
    let target = cleanup_target(|key| std::env::var(key).unwrap_or_default())?;
    reconcile(
        &target,
        OffsetDateTime::now_utc(),
        upload_api::request,
        std::thread::sleep,
        &mut std::io::stdout().lock(),
    )
}

fn timestamp(raw: &Value) -> Result<i128> {
    raw.as_str()
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
        .map(|t| t.unix_timestamp_nanos())
        .ok_or(Error::Upload("invalid GitHub timestamp"))
}

fn id(raw: &Value) -> Result<u64> {
    raw.as_u64()
        .filter(|n| *n > 0)
        .ok_or(Error::Upload("invalid GitHub ID"))
}

fn array(raw: &Value) -> Result<&[Value]> {
    raw.as_array()
        .map(Vec::as_slice)
        .ok_or(Error::Upload("expected a GitHub list"))
}

fn release_ids(now: OffsetDateTime, response: &Value) -> Result<Vec<u64>> {
    let day_ago = (now - time::Duration::DAY).unix_timestamp_nanos();
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    let pages = array(response)?;
    if pages.is_empty() {
        return Err(Error::Upload("missing release inventory"));
    }
    for page in pages {
        let releases = &page["data"]["repository"]["releases"];
        for row in array(&releases["nodes"])? {
            let release = id(&row["databaseId"])?;
            if policy::scan_release(release, timestamp(&row["updatedAt"])?, day_ago, now.hour())
                && seen.insert(release)
            {
                selected.push(release);
            }
        }
    }
    Ok(selected)
}

// GitHub may repeat a row across pages. Count distinct IDs, retain the last
// observation of each row, and visit them in order of first appearance.
fn inventory(pages: &Value, field: &str) -> Result<Option<Vec<Value>>> {
    let pages = array(pages)?;
    let mut total = 0;
    let mut slots = HashMap::new();
    let mut rows = Vec::new();
    for page in pages {
        total = total.max(
            page["total_count"]
                .as_u64()
                .ok_or(Error::Upload("missing inventory count"))?,
        );
        for row in array(&page[field])? {
            let key = id(&row["id"])?;
            let index = *slots.entry(key).or_insert(rows.len());
            if index == rows.len() {
                rows.push(row.clone());
            } else {
                rows[index] = row.clone();
            }
        }
    }
    Ok(policy::complete_inventory(pages.len(), total, rows.len()).then_some(rows))
}

type Request<'a> = dyn FnMut(&[&str], bool) -> Result<Option<Value>> + 'a;

fn list(request: &mut Request, path: &str) -> Result<Value> {
    request(&[path, "--paginate", "--slurp"], false)?
        .ok_or(Error::Upload("missing Actions inventory"))
}

struct ActiveRun {
    start: i128,
    run: u64,
    attempt: u64,
    jobs: Option<Vec<i128>>,
}

fn active_runs(
    repository: &str,
    request: &mut Request,
    sleep: &mut impl FnMut(Duration),
) -> Result<Vec<ActiveRun>> {
    let path = format!("{repository}/actions/runs?status=in_progress&per_page=100");
    for delay in [1, 2, 0] {
        if let Some(runs) = inventory(&list(request, &path)?, "workflow_runs")? {
            return runs
                .iter()
                .map(|run| {
                    Ok(ActiveRun {
                        start: timestamp(&run["run_started_at"])?,
                        run: id(&run["id"])?,
                        attempt: id(&run["run_attempt"])?,
                        jobs: None,
                    })
                })
                .collect();
        }
        if delay > 0 {
            sleep(Duration::from_secs(delay));
        }
    }
    Err(Error::Upload("Incomplete inventory of active Actions runs"))
}

fn active_at(
    repository: &str,
    request: &mut Request,
    runs: &mut [ActiveRun],
    created: i128,
) -> Result<bool> {
    for run in runs {
        if run.start > created {
            continue;
        }
        let starts = match &run.jobs {
            Some(starts) => starts,
            None => {
                let path = format!(
                    "{repository}/actions/runs/{}/attempts/{}/jobs?per_page=100",
                    run.run, run.attempt
                );
                let jobs = inventory(&list(request, &path)?, "jobs")?
                    .ok_or(Error::Upload("Incomplete inventory of publisher jobs"))?;
                let mut starts = Vec::new();
                for job in jobs {
                    let status = job["status"]
                        .as_str()
                        .ok_or(Error::Upload("missing job status"))?;
                    if status == "in_progress" {
                        starts.push(timestamp(&job["started_at"])?);
                    }
                }
                run.jobs.insert(starts)
            }
        };
        if starts
            .iter()
            .any(|&job| policy::possible_uploader(run.start, job, created))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn reservation(row: &Value) -> Result<Option<Reservation<'_>>> {
    let state = row["state"].as_str().unwrap_or_default();
    let login = row["uploader"]["login"].as_str().unwrap_or_default();
    let digestless = row
        .get("digest")
        .is_some_and(|digest| digest.is_null() || digest == "");
    if !policy::bot_upload(state, digestless, login) {
        return Ok(None);
    }
    let created_at = timestamp(&row["created_at"])?;
    let updated_at = timestamp(&row["updated_at"])?;
    let present = |key| row.get(key).ok_or(Error::Upload("missing starter field"));
    let (Some(asset_id), Some(size)) = (present("id")?.as_u64(), present("size")?.as_u64()) else {
        return Ok(None);
    };
    Ok(Some(Reservation {
        id: asset_id,
        name: present("name")?
            .as_str()
            .ok_or(Error::Upload("invalid asset name"))?,
        size,
        state,
        digestless,
        login,
        uploader: row["uploader"]["id"].as_u64().filter(|id| *id > 0),
        created: row["created_at"].as_str().unwrap_or_default(),
        updated: row["updated_at"].as_str().unwrap_or_default(),
        created_at,
        updated_at,
    }))
}

// The hourly job emits ASCII JSON lines, including UTF-16 escapes in names.
fn quoted(text: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for unit in Value::from(text).to_string().encode_utf16() {
        if unit < 127 {
            encoded.push(unit as u8 as char);
        } else {
            write!(encoded, "\\u{unit:04x}").expect("writing to String");
        }
    }
    encoded
}

struct Pending {
    release: u64,
    asset: Value,
    unique: bool,
    active: bool,
}

fn reconcile(
    target: &CleanupTarget,
    now: OffsetDateTime,
    mut request: impl FnMut(&[&str], bool) -> Result<Option<Value>>,
    mut sleep: impl FnMut(Duration),
    out: &mut impl Write,
) -> Result<()> {
    let CleanupTarget { owner, repo } = target;
    let repository = format!("repos/{owner}/{repo}");
    let releases = request(
        &[
            "graphql",
            "-f",
            &format!("query={RELEASES}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("repo={repo}"),
            "--paginate",
            "--slurp",
        ],
        false,
    )?
    .ok_or(Error::Upload("missing release inventory"))?;
    let ids = release_ids(now, &releases)?;
    let cutoff = (now - time::Duration::HOUR).unix_timestamp_nanos();
    let mut runs: Option<Vec<ActiveRun>> = None;
    let mut pending = Vec::new();
    for &release in &ids {
        let path = format!("{repository}/releases/{release}/assets?per_page=100");
        let Some(pages) = request(&[&path, "--paginate", "--slurp"], true)? else {
            continue;
        };
        let mut names = HashMap::new();
        let mut rows = Vec::new();
        for page in array(&pages)? {
            for row in array(page)? {
                let name = row["name"]
                    .as_str()
                    .ok_or(Error::Upload("unnamed Release asset"))?;
                *names.entry(name).or_insert(0usize) += 1;
                rows.push(row);
            }
        }
        for row in rows {
            let Some(first) = reservation(row)?.filter(|first| policy::stale_upload(first, cutoff))
            else {
                continue;
            };
            let unique = names[first.name] == 1;
            if !unique {
                continue;
            }
            let inventory = match &mut runs {
                Some(runs) => runs,
                None => runs.insert(active_runs(&repository, &mut request, &mut sleep)?),
            };
            let active = active_at(&repository, &mut request, inventory, first.created_at)?;
            if !active {
                pending.push(Pending {
                    release,
                    asset: row.clone(),
                    unique,
                    active,
                });
            }
        }
    }
    // Wait once for the entire scan. No write is possible until every inventory
    // needed to exclude an active uploader has completed.
    if !pending.is_empty() {
        sleep(Duration::from_secs(120));
    }
    let mut cleared = 0usize;
    for item in pending {
        let release = item.release;
        let Some(parent) = request(&[&format!("{repository}/releases/{release}")], true)? else {
            continue;
        };
        let observed = id(&parent["id"])?;
        let mutable = parent["immutable"] == false;
        if observed != release || !mutable {
            continue;
        }
        let first = reservation(&item.asset)?.ok_or(Error::Upload("invalid reservation"))?;
        let path = format!("{repository}/releases/assets/{}", first.id);
        let Some(asset) = request(&[&path], true)? else {
            continue;
        };
        let Some(current) = reservation(&asset)? else {
            continue;
        };
        if !policy::may_remove(
            &first,
            &current,
            cutoff,
            item.unique,
            item.active,
            release,
            observed,
            mutable,
        )
        .ok_or(Error::Upload(
            "missing uploader ID for unchanged reservation",
        ))? {
            continue;
        }
        let tag = parent["tag_name"]
            .as_str()
            .ok_or(Error::Upload("missing release tag"))?;
        request(&[&path, "--method", "DELETE"], true)?;
        if request(&[&path], true)?.is_some() {
            return Err(Error::AssetPresent(first.id));
        }
        writeln!(
            out,
            r#"{{"result": "cleared", "release": {}, "tag": {}, "asset": {}, "name": {}, "size": {}, "updated": {}}}"#,
            release,
            quoted(tag),
            first.id,
            quoted(first.name),
            first.size,
            quoted(first.updated)
        )?;
        out.flush()?;
        cleared += 1;
    }
    writeln!(
        out,
        r#"{{"releases": {}, "reservations": {}, "apply": true}}"#,
        ids.len(),
        cleared
    )?;
    Ok(())
}
