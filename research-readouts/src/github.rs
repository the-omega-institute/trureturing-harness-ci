use crate::input::{Result, decode, error, text, time};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::LazyLock;

const REPO: &str = "the-omega-institute/trureturing";
static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/the-omega-institute/trureturing/(issues|pull)/([0-9]+)(?:#issuecomment-([0-9]+))?$").unwrap()
});
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ms)^\x60{3}research-(prereg|terminal)-v1[ \t]*\n(.*?)\n\x60{3}[ \t]*$").unwrap()
});

pub fn path(url: &str) -> Result<String> {
    let c = URL
        .captures(url)
        .ok_or_else(|| error("EVIDENCE_URL", url))?;
    Ok(if let Some(comment) = c.get(3) {
        format!("repos/{REPO}/issues/comments/{}", comment.as_str())
    } else {
        format!("repos/{REPO}/issues/{}", &c[2])
    })
}
pub fn unit_url(url: &str) -> bool {
    URL.captures(url)
        .is_some_and(|c| &c[1] == "issues" && !c[2].starts_with('0') && c.get(3).is_none())
}
pub fn comment_url(issue: &str, url: &str) -> bool {
    url.strip_prefix(issue)
        .and_then(|s| s.strip_prefix("#issuecomment-"))
        .is_some_and(|digits| {
            !digits.is_empty()
                && !digits.starts_with('0')
                && digits.bytes().all(|c| c.is_ascii_digit())
        })
}
pub fn blocks(v: &Value) -> Result<Vec<(String, Value)>> {
    let body = v["body"]
        .as_str()
        .ok_or_else(|| error("TEXT", "carrier.body"))?;
    let mut records = Vec::new();
    for m in BLOCK.captures_iter(body) {
        records.push((m[1].to_string(), decode(&m[2])?));
    }
    let tagged = body
        .split('\n')
        .filter(|l| l.starts_with("\x60\x60\x60research-"))
        .count();
    if tagged != records.len() {
        return Err(error("BLOCK", &v["html_url"]));
    }
    Ok(records)
}
pub fn carrier(v: &Value, as_of: i64) -> Result<&str> {
    if !v.is_object() {
        return Err(error("CARRIER", "expected a GitHub REST issue/comment"));
    }
    for field in ["html_url", "body", "created_at", "updated_at"] {
        if v.get(field).is_none() {
            return Err(error("FIELDS", format!("carrier lacks {field}")));
        }
    }
    let url = text(&v["html_url"], "html_url")?;
    path(url)?;
    if !v["body"].is_string() {
        return Err(error("TEXT", "carrier.body"));
    }
    let created = time(&v["created_at"])?;
    let updated = time(&v["updated_at"])?;
    if created > updated || updated > as_of {
        return Err(error("CARRIER_TIME", url));
    }
    Ok(url)
}
pub fn citation<'a>(reference: &'a Value, sources: &BTreeMap<&str, &Value>) -> Result<&'a str> {
    crate::input::fields(reference, &["url", "excerpt"], "evidence reference")?;
    let url = text(&reference["url"], "evidence.url")?;
    let excerpt = text(&reference["excerpt"], "evidence.excerpt")?;
    path(url)?;
    let source = sources
        .get(url)
        .ok_or_else(|| error("DANGLING_EVIDENCE", url))?;
    if !source["body"].as_str().unwrap_or("").contains(excerpt) {
        return Err(error("EVIDENCE_MISMATCH", url));
    }
    Ok(excerpt)
}
fn fetch(path: &str, paginate: bool) -> Result<Value> {
    let mut cmd = Command::new("gh");
    cmd.args(["api", path]);
    if paginate {
        cmd.args(["--paginate", "--slurp"]);
    }
    let output = cmd.output().map_err(|e| error("FETCH", e))?;
    if !output.status.success() {
        return Err(error("FETCH", format!("{path}: {}", output.status)));
    }
    decode(std::str::from_utf8(&output.stdout).map_err(|e| error("FETCH", e))?)
}
pub fn load(numbers: &[u64]) -> Result<Value> {
    let mut issues = Vec::new();
    let mut refs = BTreeSet::new();
    let mut sources = BTreeSet::new();
    for n in numbers {
        if *n == 0 {
            return Err(error("ISSUE_IDENTITY", n));
        }
        let issue_path = format!("repos/{REPO}/issues/{n}");
        let issue = fetch(&issue_path, false)?;
        let pages = fetch(&format!("{issue_path}/comments"), true)?;
        let mut comments = Vec::new();
        for page in pages
            .as_array()
            .ok_or_else(|| error("FETCH", "expected comment pages"))?
        {
            comments.extend(
                page.as_array()
                    .ok_or_else(|| error("FETCH", "expected a comment array"))?
                    .iter()
                    .cloned(),
            );
        }
        for item in std::iter::once(&issue).chain(comments.iter()) {
            sources.insert(carrier(item, i64::MAX)?.to_owned());
            for (kind, block) in blocks(item)? {
                if kind == "terminal" {
                    for name in ["evidence", "shape_evidence"] {
                        if let Some(url) = block[name]["url"].as_str() {
                            refs.insert(url.to_owned());
                        }
                    }
                }
            }
        }
        issues.push(json!({"issue":issue,"comments":comments}));
    }
    let mut evidence = Vec::new();
    for url in refs.difference(&sources) {
        let fetched = fetch(&path(url)?, false)?;
        if fetched["html_url"].as_str() != Some(url) {
            return Err(error("EVIDENCE_IDENTITY", url));
        }
        evidence.push(fetched);
    }
    Ok(json!({"issues":issues,"evidence":evidence}))
}
