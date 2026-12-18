use crate::{Result, object, policy};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::{env, fs};

const CONSUMER: &str = "the-omega-institute/trureturing";
const TOOLS: &str = "the-omega-institute/trureturing-tools";
const PIN: &str = "Meta/tools-release.json";
const FILEMAP: &str = "Meta/FILEMAP.toml";
const WORKFLOW: &str = ".github/workflows/ci-current.yml";
const PROTECTED_RECEIPTS: &str =
    "Verify the selected jobs' receipts on a protected integration push";
const ACTIONS_BOT: u64 = 41898282;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    PullRequest,
    Push,
}

impl Event {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pull_request" => Some(Self::PullRequest),
            "push" => Some(Self::Push),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::PullRequest => "pull_request",
            Self::Push => "push",
        }
    }
}

fn output(program: &str, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if program == "git" {
        command.env("GIT_NO_LAZY_FETCH", "1");
    }
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn()?;
    let sent = input.map(|bytes| child.stdin.take().expect("piped stdin").write_all(bytes));
    let result = child.wait_with_output()?;
    if !result.status.success() {
        return Err(format!(
            "{program} {} ({}) {}",
            args.join(" "),
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        )
        .into());
    }
    if let Some(sent) = sent {
        sent?;
    }
    Ok(result.stdout)
}

fn git(args: &[&str]) -> Result<Vec<u8>> {
    output("git", args, None)
}

fn github(repo: &str, endpoint: &str, flags: &[&str]) -> Result<Vec<u8>> {
    let path = format!("repos/{repo}/{endpoint}");
    let mut args = vec!["api", "--hostname", "github.com"];
    args.extend_from_slice(flags);
    args.push(&path);
    output("gh", &args, None)
}

fn api<T: DeserializeOwned>(repo: &str, endpoint: &str) -> Result<T> {
    Ok(serde_json::from_slice(&github(repo, endpoint, &[])?)?)
}

fn url_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    encoded
}

fn pages<T: DeserializeOwned>(repo: &str, endpoint: &str, flags: &[&str]) -> Result<Vec<T>> {
    let mut args = vec!["--paginate", "--slurp"];
    args.extend_from_slice(flags);
    let pages: Vec<T> = serde_json::from_slice(&github(repo, endpoint, &args)?)?;
    if pages.is_empty() {
        return Err(format!("missing GitHub pages for {endpoint}").into());
    }
    Ok(pages)
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn oid(value: &str) -> Result<&str> {
    if !hex(value, 40) {
        return Err("invalid retirement Git object ID".into());
    }
    Ok(value)
}

#[derive(Deserialize)]
struct Sha {
    sha: String,
}

#[derive(Deserialize)]
struct GitCommit {
    sha: String,
    tree: Sha,
    parents: Vec<Sha>,
}

fn consumer_commit(sha: &str) -> Result<GitCommit> {
    let commit: GitCommit = api(CONSUMER, &format!("git/commits/{}", oid(sha)?))?;
    if commit.sha != sha {
        return Err(format!("mismatched consumer commit {sha}").into());
    }
    oid(&commit.tree.sha)?;
    for parent in &commit.parents {
        oid(&parent.sha)?;
    }
    Ok(commit)
}

fn consumer_blob(sha: &str) -> Result<Vec<u8>> {
    // Historical blobs need not be present in the sparse checkout, which has no Git credentials.
    let bytes = github(
        CONSUMER,
        &format!("git/blobs/{}", oid(sha)?),
        &[
            "--allow-escape-sequences",
            "-H",
            "Accept: application/vnd.github.raw+json",
        ],
    )?;
    let actual = output("git", &["hash-object", "--stdin"], Some(&bytes))?;
    if std::str::from_utf8(&actual)?.trim_end() != sha {
        return Err(format!("mismatched consumer blob {sha}").into());
    }
    Ok(bytes)
}

fn single_candidate(base: &str, head: &str) -> Result<bool> {
    #[derive(Deserialize)]
    struct Compare {
        base_commit: Sha,
        ahead_by: usize,
        commits: Vec<Sha>,
    }
    let pages = pages::<Compare>(
        CONSUMER,
        &format!("compare/{base}...{head}?per_page=100"),
        &[],
    )?;
    Ok(pages
        .iter()
        .all(|page| page.base_commit.sha == base && page.ahead_by == 1)
        && pages
            .iter()
            .flat_map(|page| &page.commits)
            .map(|commit| commit.sha.as_str())
            .eq([head]))
}

fn file_type(path: &str) -> Result<Option<fs::FileType>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata.file_type())),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

pub fn classify_pin() -> Result<policy::CheckedPin> {
    let workspace = env::var_os("GITHUB_WORKSPACE").ok_or("missing GITHUB_WORKSPACE")?;
    let root = git(&["rev-parse", "--show-toplevel"])?;
    if root.strip_suffix(b"\n") != Some(workspace.as_encoded_bytes())
        || env::current_dir()? != Path::new(&workspace)
    {
        return Err("tools pin requires the checked-out workspace root".into());
    }
    let head = git(&["rev-parse", "--verify", "HEAD"])?;
    let head = std::str::from_utf8(&head)?.trim_end();
    if head != env::var("GITHUB_SHA")? {
        return Err("tools pin checkout differs from GITHUB_SHA".into());
    }
    if file_type("Meta")?.is_some_and(|kind| kind.is_symlink()) {
        return Err("symlinked Meta directory".into());
    }

    let entry = git(&[
        "ls-tree",
        "--format=%(objectmode) %(objecttype) %(objectname)",
        head,
        "--",
        PIN,
    ])?;
    let entry = std::str::from_utf8(&entry)?.trim_end();
    let working = file_type(PIN)?;
    let blob = entry
        .strip_prefix("100644 blob ")
        .or_else(|| entry.strip_prefix("100755 blob "));
    let matching = if let Some(expected) = blob
        && working.is_some_and(|kind| kind.is_file())
    {
        let hash = git(&["hash-object", "--", PIN])?;
        std::str::from_utf8(&hash)?.trim_end() == expected
    } else {
        false
    };
    Ok(policy::checked_pin(
        entry.is_empty(),
        blob.is_some(),
        working.is_none(),
        working.is_some_and(|kind| kind.is_file()),
        matching,
    ))
}

fn local_merge() -> Result<(String, String, String)> {
    // A shallow boundary omits the parents from revision walks, but the raw commit
    // still records all its parents. A depth-two checkout contains both parent trees.
    let commit = git(&["cat-file", "commit", "HEAD"])?;
    let mut lines = commit
        .split(|byte| *byte == b'\n')
        .take_while(|line| !line.is_empty());
    let tree = lines
        .next()
        .and_then(|line| line.strip_prefix(b"tree "))
        .ok_or("missing checkout tree")?;
    let parents: Vec<_> = lines
        .filter_map(|line| line.strip_prefix(b"parent "))
        .collect();
    let [base, head] = parents.as_slice() else {
        return Err("tools retirement requires a two-parent consumer merge".into());
    };
    Ok((
        oid(std::str::from_utf8(base)?)?.into(),
        oid(std::str::from_utf8(head)?)?.into(),
        oid(std::str::from_utf8(tree)?)?.into(),
    ))
}

fn is_pin_row(line: &[u8]) -> bool {
    let Some(field) = line.trim_ascii_start().strip_prefix(b"{") else {
        return false;
    };
    let Some(value) = field.trim_ascii_start().strip_prefix(b"pattern") else {
        return false;
    };
    let Some(value) = value.trim_ascii_start().strip_prefix(b"=") else {
        return false;
    };
    value
        .trim_ascii_start()
        .strip_prefix(b"\"Meta/tools-release.json\"")
        .is_some_and(|rest| matches!(rest.trim_ascii_start().first(), Some(b',' | b'}')))
}

// Both archives have the same 360 tools rows. The pin and 214 rows retire together.
const LOCK_CAE760EF: &str = "ef891ef59b41b99f7b88b4af4e9233b6bd00388e";
const LOCK_865A9DBF: &str = "02ef4833e8be0c29590bef5bfc36ebb734e331d5";
const INVENTORY: &str = "2a8606d7ebb5f5f1fdf78866cbc663b556d12c95890007f7b7d24b63ff3b4f91";
const REMOVED: &str = "ac4ee8264c7c997339a5c6a1365d39c16f832e5d6b56db44d15a7034eafc8724";

fn digest_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn check_filemap(
    before: &[u8],
    after: &[u8],
    predecessor: &str,
    inventory: &str,
    removed: &str,
) -> Result<()> {
    let mut rows = after.split_inclusive(|byte| *byte == b'\n').peekable();
    let mut original = Sha256::new();
    let mut deleted = Sha256::new();
    let source = before.split_inclusive(|byte| *byte == b'\n');
    match source.clone().filter(|row| is_pin_row(row)).count() {
        0 => return Err("missing FILEMAP pin row".into()),
        1 => (),
        _ => return Err("multiple FILEMAP pin rows".into()),
    }
    let mut removed_tools = false;
    for row in source {
        let pin = is_pin_row(row);
        let tool = row.starts_with(b"  { pattern = \"tools/");
        if pin || tool {
            original.update(row);
        }
        if !pin && rows.next_if_eq(&row).is_some() {
            continue;
        }
        if tool {
            removed_tools = true;
        } else if !pin {
            return Err(
                "tools retirement must remove exactly the FILEMAP pin row or reviewed archive rows"
                    .into(),
            );
        }
        deleted.update(row);
    }
    if rows.next().is_some() {
        return Err("tools retirement must not append FILEMAP content".into());
    }
    if !policy::reviewed_archive_removal(
        predecessor.as_bytes(),
        LOCK_CAE760EF.as_bytes(),
        LOCK_865A9DBF.as_bytes(),
        removed_tools,
        digest_hex(&original.finalize()).as_bytes(),
        inventory.as_bytes(),
        digest_hex(&deleted.finalize()).as_bytes(),
        removed.as_bytes(),
    ) {
        return Err("unreviewed FILEMAP archive retirement".into());
    }
    Ok(())
}

#[cfg(test)]
mod archive_tests {
    use super::*;

    #[test]
    fn only_reviewed_deletions_preserve_independent_and_unrelated_rows() {
        let pin = "  { pattern = \"Meta/tools-release.json\" },\n";
        let old = "  { pattern = \"tools/Makefile\" },\n";
        let kept = "  { pattern = \"tools/Architecture/*.txt\" },\n";
        let other = "  { pattern = \"Meta/current.toml\" },\r\n";
        let end = "  { pattern = \"tools/LICENSE\" },\n";
        let before = format!("{pin}{other}{old}{kept}{end}]");
        let after = format!("{other}{kept}]");
        let digest = |text: String| digest_hex(&Sha256::digest(text.as_bytes()));
        let inventory = digest(format!("{pin}{old}{kept}{end}"));
        let removed = digest(format!("{pin}{old}{end}"));
        let check = |input: &str, output: &str, lock| {
            check_filemap(
                input.as_bytes(),
                output.as_bytes(),
                lock,
                &inventory,
                &removed,
            )
        };
        let invalid_outputs = [
            before.replace(pin, ""),
            format!("{other}{kept}{end}]"),
            format!("{other}{old}]"),
            format!("{other}]"),
            format!("{after}\n"),
            format!("{kept}{other}]"),
            after.replace("*.txt", "*.md"),
            after.replace("\r\n", "\n"),
        ];
        let changed = |text: &str| text.replace("*.txt", "*.md");
        for lock in [
            "02ef4833e8be0c29590bef5bfc36ebb734e331d5",
            "ef891ef59b41b99f7b88b4af4e9233b6bd00388e",
        ] {
            assert!(check(&before, &after, lock).is_ok(), "{lock}");
            for bad in &invalid_outputs {
                assert!(check(&before, bad, lock).is_err(), "{lock} accepted {bad}");
            }
            assert!(check(&format!("{pin}{before}"), &after, lock).is_err());
            assert!(check(&before.replace("LICENSE", "license"), &after, lock).is_err());
            assert!(check(&changed(&before), &changed(&after), lock).is_err());
        }
        let unregistered = "ef891ef59b41b99f7b88b4af4e9233b6bd00388f";
        assert!(check(&before, &after, unregistered).is_err());
        assert!(check(&before, &before.replace(pin, ""), "older lock").is_ok());
    }
}

fn check_patch(base_tree: &str, result_tree: &str) -> Result<String> {
    let raw = git(&[
        "diff-tree",
        "--no-commit-id",
        "--no-renames",
        "--raw",
        "--no-abbrev",
        "--ignore-submodules=none",
        "-r",
        "-z",
        base_tree,
        result_tree,
    ])?;
    let changes: Vec<_> = std::str::from_utf8(&raw)?.split('\0').collect();
    let [filemap_change, FILEMAP, pin_change, PIN, ""] = changes.as_slice() else {
        return Err("tools retirement must only delete the pin and edit FILEMAP".into());
    };
    let filemap: Vec<_> = filemap_change.split_ascii_whitespace().collect();
    let [old_mode @ (":100644" | ":100755"), mode, old, new, "M"] = filemap.as_slice() else {
        return Err("tools retirement must preserve the FILEMAP file mode".into());
    };
    if &old_mode[1..] != *mode {
        return Err("tools retirement must preserve the FILEMAP file mode".into());
    }
    let pin: Vec<_> = pin_change.split_ascii_whitespace().collect();
    let [
        ":100644" | ":100755",
        "000000",
        predecessor,
        "0000000000000000000000000000000000000000",
        "D",
    ] = pin.as_slice()
    else {
        return Err("tools retirement must delete the regular first-parent pin".into());
    };

    let before = consumer_blob(old)?;
    let after = consumer_blob(new)?;
    check_filemap(&before, &after, predecessor, INVENTORY, REMOVED)?;
    Ok(oid(predecessor)?.into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    version: String,
    sha256: String,
    #[serde(default, deserialize_with = "present_string")]
    workflow_sha: Option<String>,
    #[serde(default, deserialize_with = "present_string")]
    source_sha: Option<String>,
    #[serde(default, deserialize_with = "present_string")]
    previous_pin: Option<String>,
}

fn present_string<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn release_version(version: &str) -> Option<Option<&str>> {
    let version = version.strip_prefix('v')?;
    let (core, prerelease) = match version.split_once('-') {
        Some((core, suffix))
            if !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')) =>
        {
            (core, Some(suffix))
        }
        Some(_) => return None,
        None => (version, None),
    };
    let components: Vec<_> = core.split('.').collect();
    (components.len() == 3 && components.into_iter().all(digits)).then_some(prerelease)
}

fn pr_preview(suffix: Option<&str>) -> Option<&str> {
    let suffix = suffix?.strip_prefix("pr.")?;
    let (number, rest) = suffix.split_once('.')?;
    let (run, prefix) = rest.split_once(".g")?;
    (digits(number)
        && !number.starts_with('0')
        && digits(run)
        && !run.starts_with('0')
        && hex(prefix, 12))
    .then_some(prefix)
}

#[derive(Deserialize)]
struct GitObject {
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

#[derive(Deserialize)]
struct GitRef {
    object: GitObject,
}

#[derive(Deserialize)]
struct Actor {
    id: u64,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    digest: Option<String>,
    uploader: Option<Actor>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    author: Option<Actor>,
    assets: Vec<Asset>,
}

fn check_predecessor(bytes: &[u8]) -> Result<()> {
    let pin: Pin = object(std::str::from_utf8(bytes)?)?;
    let prerelease = release_version(&pin.version).ok_or("invalid predecessor tools version")?;
    let preview = pr_preview(prerelease);
    if !hex(&pin.sha256, 64)
        || [&pin.workflow_sha, &pin.previous_pin]
            .into_iter()
            .flatten()
            .any(|sha| !hex(sha, 40))
        || pin.source_sha.as_ref().is_some_and(|sha| {
            !hex(sha, 40) || !preview.is_some_and(|prefix| sha.starts_with(prefix))
        })
    {
        return Err("invalid predecessor tools pin".into());
    }

    let version = &pin.version;
    let release: Release = api(TOOLS, &format!("releases/tags/{version}"))?;
    let mut matching = release
        .assets
        .iter()
        .filter(|asset| asset.name == "trureturing-tools.tar.gz");
    let expected_digest = format!("sha256:{}", pin.sha256);
    let asset = matching.next().ok_or("missing published tools archive")?;
    if release.tag_name != *version
        || release.draft
        || release.prerelease != prerelease.is_some()
        || matching.next().is_some()
        || asset.state != "uploaded"
        || asset.digest.as_deref() != Some(&expected_digest)
    {
        return Err(
            "predecessor pin does not match the published tools archive and checksum".into(),
        );
    }

    let mut tag = api::<GitRef>(TOOLS, &format!("git/ref/tags/{version}"))?.object;
    if tag.kind == "tag" && pin.source_sha.is_none() {
        tag = api::<GitRef>(TOOLS, &format!("git/tags/{}", oid(&tag.sha)?))?.object;
    }
    let source = oid(&tag.sha)?;
    let tag_prefix = version
        .rsplit_once(".g")
        .map(|(_, suffix)| suffix)
        .filter(|suffix| hex(suffix, 12) || hex(suffix, 40));
    if tag.kind != "commit" || tag_prefix.is_some_and(|suffix| !source.starts_with(suffix)) {
        return Err("predecessor tag does not point to the expected tools commit".into());
    }
    if let Some(pinned_source) = pin.source_sha {
        if source != pinned_source
            || !release
                .author
                .is_some_and(|author| author.id == ACTIONS_BOT)
            || !asset
                .uploader
                .as_ref()
                .is_some_and(|uploader| uploader.id == ACTIONS_BOT)
        {
            return Err(
                "paired predecessor must be an Actions publication at the pinned full source SHA"
                    .into(),
            );
        }
        return Ok(());
    }

    if preview.is_some() {
        #[derive(Deserialize)]
        struct Message {
            message: String,
        }
        let commit: Message = api(TOOLS, &format!("git/commits/{source}"))?;
        let trailers = output(
            "git",
            &["interpret-trailers", "--parse"],
            Some(commit.message.as_bytes()),
        )?;
        if std::str::from_utf8(&trailers)?.lines().any(|line| {
            line.split_once(':')
                .is_some_and(|(key, _)| key.eq_ignore_ascii_case("consumer-tools-base"))
        }) {
            return Err("paired predecessor preview requires its full source_sha".into());
        }
    }

    #[derive(Deserialize)]
    struct Ancestry {
        merge_base_commit: Sha,
    }
    let branch = if prerelease.is_some() { "dev" } else { "main" };
    let comparison: Ancestry = api(TOOLS, &format!("compare/{source}...{branch}?per_page=1"))?;
    if comparison.merge_base_commit.sha != source {
        return Err(format!("predecessor tag source is absent from {TOOLS}/{branch}").into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize)]
struct PullRef {
    #[serde(rename = "ref")]
    branch: String,
    sha: String,
    repo: Option<Repository>,
}

#[derive(Deserialize)]
struct Pull {
    number: u64,
    head: PullRef,
    base: PullRef,
    created_at: String,
    closed_at: Option<String>,
    merged_at: Option<String>,
    merge_commit_sha: Option<String>,
}

#[derive(Deserialize)]
struct Association {
    number: u64,
    head: Option<AssociationRef>,
    base: Option<AssociationRef>,
}

#[derive(Deserialize)]
struct AssociationRef {
    #[serde(rename = "ref")]
    branch: Option<String>,
    sha: Option<String>,
}

#[derive(Deserialize)]
struct Run {
    id: u64,
    path: String,
    event: String,
    head_branch: String,
    head_sha: String,
    head_repository: Option<Repository>,
    created_at: String,
    pull_requests: Vec<Association>,
    run_attempt: u64,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
    completed_at: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    status: String,
    conclusion: Option<String>,
}

struct Page<T> {
    total_count: usize,
    rows: Vec<T>,
}

#[derive(Deserialize)]
struct RunPage {
    total_count: usize,
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct JobPage {
    total_count: usize,
    jobs: Vec<Job>,
}

fn complete<T>(pages: Vec<Page<T>>, id: impl Fn(&T) -> u64) -> Result<Vec<T>> {
    let count: usize = pages.iter().map(|page| page.rows.len()).sum();
    let mut seen = HashSet::new();
    if pages
        .iter()
        .any(|page| page.total_count != count || page.rows.iter().any(|row| !seen.insert(id(row))))
    {
        return Err("incomplete or duplicate GitHub Actions listing".into());
    }
    Ok(pages.into_iter().flat_map(|page| page.rows).collect())
}

fn consumer_repo(repo: &Option<Repository>) -> bool {
    repo.as_ref().is_some_and(|repo| repo.full_name == CONSUMER)
}

fn workflow_runs(event: Event, sha: &str, branch: Option<&str>) -> Result<Vec<Run>> {
    let event_name = event.name();
    let mut endpoint = format!(
        "actions/workflows/ci-current.yml/runs?event={event_name}&head_sha={sha}&per_page=100"
    );
    if let Some(branch) = branch {
        endpoint.push_str("&branch=");
        endpoint.push_str(&url_component(branch));
    }
    let mut runs = complete(
        pages::<RunPage>(CONSUMER, &endpoint, &[])?
            .into_iter()
            .map(|page| Page {
                total_count: page.total_count,
                rows: page.workflow_runs,
            })
            .collect(),
        |run| run.id,
    )?;
    if runs.len() >= 1000 {
        return Err("GitHub Actions workflow listing reached its 1000-run limit".into());
    }
    runs.retain(|run| {
        consumer_repo(&run.head_repository)
            && run.head_sha == sha
            && branch.is_none_or(|branch| run.head_branch == branch)
    });
    Ok(runs)
}

fn workflow_attempt(run: &Run, event: Event, number: u64) -> Result<Option<Run>> {
    if run.path.split('@').next() != Some(WORKFLOW) || run.event != event.name() {
        return Ok(None);
    }
    let attempt: Run = api(
        CONSUMER,
        &format!("actions/runs/{}/attempts/{number}", run.id),
    )?;
    Ok((attempt.id == run.id
        && attempt.path == run.path
        && attempt.event == run.event
        && attempt.head_branch == run.head_branch
        && attempt.head_sha == run.head_sha
        && consumer_repo(&attempt.head_repository)
        && attempt.run_attempt == number)
        .then_some(attempt))
}

fn required_job(attempt: &Run) -> Result<Option<Job>> {
    let path = format!(
        "actions/runs/{}/attempts/{}/jobs?per_page=100",
        attempt.id, attempt.run_attempt
    );
    let jobs = complete(
        pages::<JobPage>(CONSUMER, &path, &[])?
            .into_iter()
            .map(|page| Page {
                total_count: page.total_count,
                rows: page.jobs,
            })
            .collect(),
        |job| job.id,
    )?;
    let mut required = jobs.into_iter().filter(|job| job.name == "required");
    let job = required.next();
    if required.next().is_some() {
        return Err("multiple required jobs in a fixed retirement attempt".into());
    }
    Ok(job.filter(|job| job.status == "completed"))
}

fn logged_checkout(log: &[u8]) -> Option<&str> {
    let mut checkouts = log.split(|byte| *byte == b'\n').filter_map(|line| {
        let (_, command) = line.split_at(
            line.windows(b"[command]".len())
                .position(|part| part == b"[command]")?,
        );
        let command = std::str::from_utf8(command).ok()?.trim_end_matches('\r');
        let (program, sha) = command.split_once(" checkout --progress --force ")?;
        (program.ends_with("/git") && hex(sha, 40)).then_some(sha)
    });
    let merge = checkouts.next()?;
    checkouts.next().is_none().then_some(merge)
}

fn associations_match(run: &Run, pull: &Pull) -> bool {
    // GitHub can omit associations for same-repository PRs. Source, branch,
    // repository, time and the tested merge are checked independently.
    run.pull_requests.is_empty()
        || run.pull_requests.iter().any(|item| {
            item.number == pull.number
                && item.head.as_ref().is_none_or(|head| {
                    head.branch
                        .as_ref()
                        .is_none_or(|branch| *branch == pull.head.branch)
                        && head.sha.as_ref().is_none_or(|sha| *sha == pull.head.sha)
                })
                && item.base.as_ref().is_none_or(|base| {
                    base.branch
                        .as_ref()
                        .is_none_or(|branch| *branch == pull.base.branch)
                })
        })
}

fn branch_pulls(branch: &str) -> Result<Vec<Pull>> {
    let head = format!("head=the-omega-institute:{branch}");
    let mut pulls: Vec<_> = pages::<Vec<Pull>>(
        CONSUMER,
        "pulls",
        &[
            "-X",
            "GET",
            "-f",
            "state=all",
            "-f",
            &head,
            "-f",
            "per_page=100",
        ],
    )?
    .into_iter()
    .flatten()
    .filter(|other| other.head.branch == branch && consumer_repo(&other.head.repo))
    .collect();
    pulls.sort_by_key(|pull| pull.number);
    Ok(pulls)
}

fn unique_pr_at(pulls: &[Pull], pull: &Pull, time: &str) -> bool {
    // An empty Actions association can still bind the run to the only PR open
    // on its source branch when it was created. A retry belongs to that run.
    pulls
        .iter()
        .filter(|other| {
            other.created_at.as_str() <= time
                && other
                    .closed_at
                    .as_deref()
                    .is_none_or(|closed| time <= closed)
        })
        .map(|other| other.number)
        .eq([pull.number])
}

struct Reviewed<'a> {
    head: &'a str,
    base_tree: &'a str,
    result_tree: &'a str,
}

impl Reviewed<'_> {
    fn matches_merge(&self, sha: &str) -> Result<bool> {
        let commit = consumer_commit(sha)?;
        let [base, head] = commit.parents.as_slice() else {
            return Ok(false);
        };
        let base = consumer_commit(&base.sha)?;
        Ok(policy::reviewed_retirement_merge(
            commit.parents.len(),
            head.sha.as_bytes(),
            self.head.as_bytes(),
            base.tree.sha.as_bytes(),
            self.base_tree.as_bytes(),
            commit.tree.sha.as_bytes(),
            self.result_tree.as_bytes(),
        ))
    }
}

fn eligible_fixed_pull(pull: &Pull, head: &str) -> bool {
    pull.head.sha == head
        && consumer_repo(&pull.head.repo)
        && consumer_repo(&pull.base.repo)
        && pull.base.branch.starts_with("integration-")
        && pull.merged_at.is_some()
        && pull.merge_commit_sha.is_some()
}

fn check_fixed(reviewed: &Reviewed<'_>) -> Result<()> {
    let head = reviewed.head;
    let operator_branch = format!("integration-retirement-36448-{}", &head[..12]);
    let mut associated: Vec<_> =
        pages::<Vec<Pull>>(CONSUMER, &format!("commits/{head}/pulls?per_page=100"), &[])?
            .into_iter()
            .flatten()
            .collect();

    // Once the source reaches the default branch, GitHub can report only the PR
    // that introduced it there. The historical Actions runs retain the source
    // refs, including refs different from the ordinary PR's or since deleted.
    let on_dev = associated.iter().any(|pull| {
        pull.merged_at.is_some() && pull.base.branch == "dev" && consumer_repo(&pull.base.repo)
    });
    associated.retain(|pull| eligible_fixed_pull(pull, head));
    associated.sort_by_key(|pull| (pull.base.branch != operator_branch, pull.number));
    let lookup_source_refs = on_dev || associated.is_empty();

    let mut runs = workflow_runs(Event::PullRequest, head, None)?;
    runs.sort_by(|left, right| (&right.created_at, right.id).cmp(&(&left.created_at, left.id)));
    let mut checked = HashSet::new();
    let mut rejection = None;
    let mut check = |pulls: &[Pull], from_source_ref: bool| {
        for pull in pulls {
            if eligible_fixed_pull(pull, head) && checked.insert(pull.number) {
                let history = from_source_ref.then_some(pulls);
                match check_installation(reviewed, pull, &runs, history) {
                    Ok(()) => return true,
                    Err(error) => {
                        rejection.get_or_insert(error);
                    }
                }
            }
        }
        false
    };
    if check(&associated, false) {
        return Ok(());
    }
    let mut lookup_error = None;
    if lookup_source_refs {
        let source_refs: BTreeSet<_> = runs.iter().map(|run| run.head_branch.as_str()).collect();
        for branch in source_refs {
            match branch_pulls(branch) {
                Ok(pulls) => {
                    if check(&pulls, true) {
                        return Ok(());
                    }
                }
                Err(error) => {
                    lookup_error.get_or_insert(error);
                }
            }
        }
    }
    Err(rejection
        .or(lookup_error)
        .unwrap_or_else(|| "missing eligible merged fixed retirement PR for this candidate".into()))
}

fn check_installation(
    reviewed: &Reviewed<'_>,
    pull: &Pull,
    runs: &[Run],
    history: Option<&[Pull]>,
) -> Result<()> {
    let (Some(landing), Some(merged_at)) = (&pull.merge_commit_sha, &pull.merged_at) else {
        return Err("missing fixed retirement landing".into());
    };
    if !reviewed.matches_merge(landing)? {
        return Err("fixed retirement PR does not match the reviewed merge".into());
    }

    let pushes = workflow_runs(Event::Push, landing, Some(&pull.base.branch))?;
    let first = pushes.iter().min_by_key(|run| (&run.created_at, run.id));
    let first_push_error = "fixed retirement first push must pass required on attempt 1";
    let first = first
        .filter(|run| run.created_at >= *merged_at)
        .ok_or(first_push_error)?;
    let attempt = workflow_attempt(first, Event::Push, 1)?.ok_or(first_push_error)?;
    let job =
        if attempt.status == "completed" && attempt.conclusion.as_deref() == Some("success") {
            required_job(&attempt)?.filter(|job| job.conclusion.as_deref() == Some("success"))
        } else {
            None
        }
        .ok_or(first_push_error)?;
    let mut receipts = job
        .steps
        .iter()
        .filter(|step| step.name == PROTECTED_RECEIPTS);
    if !receipts.next().is_some_and(|step| {
        step.status == "completed" && step.conclusion.as_deref() == Some("success")
    }) || receipts.next().is_some()
    {
        return Err("fixed retirement first push must record the protected integration receipt on attempt 1".into());
    }

    let mut source_pulls = None;
    let pr_error = "fixed retirement PR must pass required for the reviewed tree";
    for run in runs.iter().filter(|run| {
        run.head_branch == pull.head.branch
            && pull.created_at <= run.created_at
            && run.created_at <= *merged_at
            && associations_match(run, pull)
    }) {
        for number in (1..=run.run_attempt).rev() {
            let Some(attempt) = workflow_attempt(run, Event::PullRequest, number)?
                .filter(|attempt| associations_match(attempt, pull))
            else {
                break;
            };
            if attempt.created_at > *merged_at {
                continue;
            }
            if attempt.created_at < run.created_at {
                break;
            }
            let Some(job) = required_job(&attempt)? else {
                continue;
            };
            let Some(completed_at) = job.completed_at.as_ref() else {
                break;
            };
            if completed_at > merged_at {
                continue;
            }
            if completed_at < &attempt.created_at {
                break;
            }

            if run.pull_requests.is_empty() && attempt.pull_requests.is_empty() {
                if history.is_none() && source_pulls.is_none() {
                    source_pulls = Some(branch_pulls(&pull.head.branch)?);
                }
                if !unique_pr_at(
                    history.or(source_pulls.as_deref()).unwrap_or_default(),
                    pull,
                    &run.created_at,
                ) {
                    break;
                }
            }
            let log = github(
                CONSUMER,
                &format!("actions/jobs/{}/logs", job.id),
                &["--allow-escape-sequences"],
            )?;
            if let Some(merge) = logged_checkout(&log)
                && reviewed.matches_merge(merge)?
            {
                return if job.conclusion.as_deref() == Some("success") {
                    Ok(())
                } else {
                    Err(pr_error.into())
                };
            }
            break;
        }
    }
    Err(pr_error.into())
}

pub fn verify() -> Result<String> {
    if env::var("GITHUB_REPOSITORY").as_deref() != Ok(CONSUMER) {
        return Err(format!("tools retirement requires a checkout of {CONSUMER}").into());
    }
    let (base, head, result_tree) = local_merge()?;
    let base_tree = git(&["rev-parse", "--verify", &format!("{base}^{{tree}}")])?;
    let base_tree = oid(std::str::from_utf8(&base_tree)?.trim_end())?;
    if consumer_commit(&head)?.parents.len() != 1 || !single_candidate(&base, &head)? {
        return Err("tools retirement requires one candidate commit".into());
    }
    let predecessor = check_patch(base_tree, &result_tree)?;
    check_predecessor(&consumer_blob(&predecessor)?)?;
    check_fixed(&Reviewed {
        head: &head,
        base_tree,
        result_tree: &result_tree,
    })?;
    Ok(head)
}
