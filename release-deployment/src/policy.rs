//! Production decisions shared by the binary and the standalone Verus check.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::{prelude::*, string::StringSliceAdditionalSpecFns};

verus! {

// UTF-8 is injective. Compare the original bytes without allocating or normalizing.
fn same(a: &str, b: &str) -> (equal: bool)
    ensures equal == (a@ == b@),
{
    proof {
        vstd::utf8::encode_utf8_decode_utf8(a@);
        vstd::utf8::encode_utf8_decode_utf8(b@);
    }
    let x = a.as_bytes();
    let y = b.as_bytes();
    if x.len() != y.len() { return false; }
    let mut i = 0;
    while i < x.len()
        invariant
            (x@ == y@) == (a@ == b@),
            i <= x.len(), x.len() == y.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] x@[j] == y@[j],
        decreases x.len() - i,
    {
        if x[i] != y[i] { return false; }
        i += 1;
    }
    assert(x@ =~= y@);
    true
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Workflow { Cache, Truth }

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub run: u64,
    pub number: u64,
}

pub fn valid_id(id: u64) -> (valid: bool)
    ensures valid == (1 <= id <= 9007199254740991),
{
    id > 0 && id <= 9_007_199_254_740_991
}

pub open spec fn hex(c: u8) -> bool {
    48 <= c <= 57 || 97 <= c <= 102
}

pub open spec fn sha(bytes: Seq<u8>) -> bool {
    bytes.len() == 40 && forall|i: int| 0 <= i < 40 ==> hex(#[trigger] bytes[i])
}

pub fn valid_source(bytes: &[u8]) -> (valid: bool)
    ensures valid == sha(bytes@),
{
    if bytes.len() != 40 { return false; }
    let mut i = 0;
    while i < 40
        invariant
            bytes.len() == 40, i <= 40,
            forall|j: int| 0 <= j < i ==> hex(#[trigger] bytes@[j]),
        decreases 40 - i,
    {
        let b = bytes[i];
        if !matches!(b, 48..=57 | 97..=102) {
            return false;
        }
        i += 1;
    }
    true
}

pub struct Publisher<'a> {
    pub repository: &'a str,
    pub server: &'a str,
    pub name: &'a str,
    pub event: &'a str,
    pub workflow_ref: &'a str,
    pub git_ref: &'a str,
    pub protected: &'a str,
    pub current: Attempt,
    pub source: &'a str,
}

pub open spec fn protected(p: Publisher) -> bool {
    p.repository@ == "the-omega-institute/trureturing"@
    && p.server@ == "https://github.com"@
    && p.git_ref@ == "refs/heads/dev"@ && p.protected@ == "true"@
    && 1 <= p.current.run <= 9007199254740991
    && 1 <= p.current.number <= 9007199254740991
    && sha(p.source.spec_bytes())
}

proof fn distinct_descriptions()
    ensures
        "Cache Release Publish"@ != "DAG and truth release"@,
        "Cache Release Publish"@ != "Cache Release Publish (writer v2)"@,
        "DAG and truth release"@ != "Cache Release Publish (writer v2)"@,
{
    reveal_strlit("Cache Release Publish");
    reveal_strlit("DAG and truth release");
    reveal_strlit("Cache Release Publish (writer v2)");
    assert("Cache Release Publish"@.len() != "Cache Release Publish (writer v2)"@.len());
    assert("Cache Release Publish"@[0] != "DAG and truth release"@[0]);
}

pub fn admit(p: &Publisher) -> (owner: Option<Workflow>)
    ensures
        (owner == Some(Workflow::Cache)) == (protected(*p)
            && p.name@ == "Cache Release Publish"@
            && p.workflow_ref@ == "the-omega-institute/trureturing/.github/workflows/cache-release-publish.yml@refs/heads/dev"@
            && (p.event@ == "push"@ || p.event@ == "schedule"@ || p.event@ == "workflow_dispatch"@)),
        (owner == Some(Workflow::Truth)) == (protected(*p)
            && p.name@ == "DAG and truth release"@
            && p.workflow_ref@ == "the-omega-institute/trureturing/.github/workflows/truth-release-publish.yml@refs/heads/dev"@
            && p.event@ == "workflow_run"@),
{
    proof { distinct_descriptions(); }
    if !same(p.repository, "the-omega-institute/trureturing") || !same(p.server, "https://github.com")
        || !same(p.git_ref, "refs/heads/dev") || !same(p.protected, "true")
        || !valid_id(p.current.run) || !valid_id(p.current.number) || !valid_source(p.source.as_bytes()) {
        return None;
    }
    if same(p.name, "Cache Release Publish")
        && same(p.workflow_ref, "the-omega-institute/trureturing/.github/workflows/cache-release-publish.yml@refs/heads/dev")
        && (same(p.event, "push") || same(p.event, "schedule") || same(p.event, "workflow_dispatch")) {
        Some(Workflow::Cache)
    } else if same(p.name, "DAG and truth release")
        && same(p.workflow_ref, "the-omega-institute/trureturing/.github/workflows/truth-release-publish.yml@refs/heads/dev")
        && same(p.event, "workflow_run") {
        Some(Workflow::Truth)
    } else {
        None
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Job { Success, Failure, Skipped, Cancelled }

proof fn distinct_results()
    ensures
        "success"@ != "failure"@, "success"@ != "cancelled"@,
        "failure"@ != "cancelled"@, "success"@ != "skipped"@,
        "failure"@ != "skipped"@, "cancelled"@ != "skipped"@,
{
    reveal_strlit("success");
    reveal_strlit("failure");
    reveal_strlit("cancelled");
    reveal_strlit("skipped");
    assert("success"@[1] != "skipped"@[1]);
    assert("success"@[0] != "failure"@[0]);
}

pub fn job(s: &str) -> (j: Option<Job>)
    ensures
        (j == Some(Job::Success)) == (s@ == "success"@),
        (j == Some(Job::Failure)) == (s@ == "failure"@),
        (j == Some(Job::Skipped)) == (s@ == "skipped"@),
        (j == Some(Job::Cancelled)) == (s@ == "cancelled"@),
{
    proof { distinct_results(); }
    if same(s, "success") { Some(Job::Success) }
    else if same(s, "failure") { Some(Job::Failure) }
    else if same(s, "skipped") { Some(Job::Skipped) }
    else if same(s, "cancelled") { Some(Job::Cancelled) }
    else { None }
}

pub fn cache_result(pin: Job, plan: Job, prepare: Job, coordinate: Job, finish: Job)
    -> (result: &'static str)
    ensures
        (result@ == "cancelled"@) == (pin == Job::Cancelled || plan == Job::Cancelled
            || prepare == Job::Cancelled || coordinate == Job::Cancelled || finish == Job::Cancelled),
        (result@ == "success"@) == (pin == Job::Success && finish == Job::Success
            && (plan == Job::Success || plan == Job::Skipped)
            && (prepare == Job::Success || prepare == Job::Skipped)
            && (coordinate == Job::Success || coordinate == Job::Skipped)),
        result@ == "success"@ || result@ == "cancelled"@ || result@ == "failure"@,
{
    proof { distinct_results(); }
    if matches!(pin, Job::Cancelled) || matches!(plan, Job::Cancelled)
        || matches!(prepare, Job::Cancelled) || matches!(coordinate, Job::Cancelled)
        || matches!(finish, Job::Cancelled) {
        "cancelled"
    } else if matches!(pin, Job::Success) && matches!(finish, Job::Success)
        && !matches!(plan, Job::Failure) && !matches!(prepare, Job::Failure)
        && !matches!(coordinate, Job::Failure) {
        "success"
    } else {
        "failure"
    }
}

pub fn truth_result(pin: Job, older: bool, older_build: Job, older_publish: Job, build: Job, publish: Job)
    -> (result: &'static str)
    ensures
        (result@ == "cancelled"@) == (pin == Job::Cancelled || build == Job::Cancelled
            || publish == Job::Cancelled || (older
                && (older_build == Job::Cancelled || older_publish == Job::Cancelled))),
        (result@ == "success"@) == (pin == Job::Success && build == Job::Success
            && publish == Job::Success
            && (!older || (older_build == Job::Success && older_publish == Job::Success))),
        result@ == "success"@ || result@ == "cancelled"@ || result@ == "failure"@,
{
    proof { distinct_results(); }
    if matches!(pin, Job::Cancelled) || matches!(build, Job::Cancelled)
        || matches!(publish, Job::Cancelled) || (older
            && (matches!(older_build, Job::Cancelled) || matches!(older_publish, Job::Cancelled))) {
        "cancelled"
    } else if matches!(pin, Job::Success) && matches!(build, Job::Success)
        && matches!(publish, Job::Success)
        && (!older || (matches!(older_build, Job::Success) && matches!(older_publish, Job::Success))) {
        "success"
    } else {
        "failure"
    }
}

pub open spec fn terminal_state(s: Seq<char>) -> bool {
    s == "success"@ || s == "failure"@ || s == "inactive"@ || s == "error"@
}

fn terminal(s: &str) -> (done: bool)
    ensures done == terminal_state(s@),
{
    same(s, "success") || same(s, "failure") || same(s, "inactive") || same(s, "error")
}

proof fn empty_utf8(s: &str)
    ensures (s@.len() == 0) == (s.spec_bytes().len() == 0),
{
    vstd::utf8::encode_utf8_decode_utf8(s@);
}

pub fn status(latest: &str, conclusion: &str) -> (write: Option<&'static str>)
    ensures
        write.is_none() == (if conclusion.spec_bytes().len() == 0 {
            terminal_state(latest@) || latest@ == "in_progress"@
        } else if conclusion@ == "success"@ || conclusion@ == "failure"@ {
            latest@ == conclusion@
        } else { latest@ == "error"@ }),
        write.is_some() ==> write.unwrap()@ == (if conclusion.spec_bytes().len() == 0 { "in_progress"@ }
            else if conclusion@ == "success"@ || conclusion@ == "failure"@ { conclusion@ }
            else { "error"@ }),
{
    proof { empty_utf8(conclusion); }
    let state = if conclusion.is_empty() {
        if terminal(latest) { return None; }
        "in_progress"
    } else if same(conclusion, "success") { "success" }
    else if same(conclusion, "failure") { "failure" }
    else { "error" };
    if same(state, latest) { None } else { Some(state) }
}

// Cache's original observer and loning share one description on subsequent attempts.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Generation { Original, WriterV2 }

pub fn owned(owner: Workflow, creator: &str, description: &str) -> (g: Option<Generation>)
    ensures
        (g == Some(Generation::WriterV2)) == (owner == Workflow::Cache
            && creator@ == "github-actions[bot]"@ && description@ == "Cache Release Publish (writer v2)"@),
        (g == Some(Generation::Original)) == (
            (creator@ == "github-actions[bot]"@ && ((owner == Workflow::Cache
                && description@ == "Cache Release Publish"@)
                || (owner == Workflow::Truth && description@ == "DAG and truth release"@)))
            || (owner == Workflow::Cache && creator@ == "loning"@ && description@ == "Lean 编译缓存发布"@)),
{
    proof {
        distinct_descriptions();
        reveal_strlit("loning");
        reveal_strlit("github-actions[bot]");
        assert("loning"@.len() != "github-actions[bot]"@.len());
    }
    if matches!(owner, Workflow::Cache) && same(creator, "loning") && same(description, "Lean 编译缓存发布") {
        return Some(Generation::Original);
    }
    if !same(creator, "github-actions[bot]") { return None; }
    match owner {
        Workflow::Cache if same(description, "Cache Release Publish (writer v2)") => Some(Generation::WriterV2),
        Workflow::Cache if same(description, "Cache Release Publish") => Some(Generation::Original),
        Workflow::Truth if same(description, "DAG and truth release") => Some(Generation::Original),
        _ => None,
    }
}

pub fn description(owner: Workflow, previous: Option<Generation>) -> (name: &'static str)
    ensures
        (name@ == "DAG and truth release"@) == (owner == Workflow::Truth),
        (name@ == "Cache Release Publish"@) == (owner == Workflow::Cache
            && previous == Some(Generation::Original)),
        (name@ == "Cache Release Publish (writer v2)"@) == (owner == Workflow::Cache
            && previous != Some(Generation::Original)),
{
    proof { distinct_descriptions(); }
    match owner {
        Workflow::Truth => "DAG and truth release",
        Workflow::Cache if matches!(previous, Some(Generation::Original)) => "Cache Release Publish",
        Workflow::Cache => "Cache Release Publish (writer v2)",
    }
}

pub fn consistent(source: &str, generation: Generation, row_sha: &str, row: Generation,
                  duplicate: bool) -> (ok: bool)
    ensures ok == (!duplicate && source@ == row_sha@ && generation == row && sha(row_sha.spec_bytes())),
{
    !duplicate && same(source, row_sha) && valid_source(row_sha.as_bytes())
        && matches!((generation, row), (Generation::Original, Generation::Original)
            | (Generation::WriterV2, Generation::WriterV2))
}

pub fn accepted(id: u64, source: &str, returned_sha: &str) -> (ok: bool)
    ensures ok == (1 <= id <= 9007199254740991 && source@ == returned_sha@),
{
    valid_id(id) && same(source, returned_sha)
}

pub fn window(run: u64, observed: u64, first: u64, last: u64) -> (bounds: Option<(u64, u64)>)
    ensures bounds.is_some() == (run == observed && 1 <= first <= last <= 9007199254740991),
        bounds.is_some() ==> bounds.unwrap() == (first, last),
{
    if run == observed && first > 0 && first <= last && valid_id(last) {
        Some((first, last))
    } else {
        None
    }
}

pub fn pending(current: Attempt, key: Attempt, latest: &str) -> (recover: bool)
    ensures recover == ((current.run != key.run || current.number != key.number)
        && !terminal_state(latest@)),
{
    (current.run != key.run || current.number != key.number) && !terminal(latest)
}

pub struct Historical<'a> {
    pub key: Attempt,
    pub name: &'a str,
    pub path: &'a str,
    pub branch: &'a str,
    pub repository: &'a str,
    pub event: &'a str,
    pub status: &'a str,
    pub conclusion: &'a str,
}

#[derive(Debug, Copy, Clone)]
pub enum Recovery { Ignore, Update(u64), CheckJobs }

pub fn recovery(owner: Workflow, key: Attempt, run: &Historical, existing: Option<u64>) -> (route: Recovery)
    ensures
        (route is Update) ==> existing.is_some() && route == Recovery::Update(existing.unwrap()),
        (route is CheckJobs) == (!(route is Ignore) && existing.is_none()),
        !(route is Ignore) == (key.run == run.key.run && key.number == run.key.number
        && run.branch@ == "dev"@ && run.repository@ == "the-omega-institute/trureturing"@
        && run.status@ == "completed"@ && run.conclusion.spec_bytes().len() != 0
        && match owner {
            Workflow::Cache => run.name@ == "Cache Release Publish"@
                && run.path@ == ".github/workflows/cache-release-publish.yml"@
                && (run.event@ == "push"@ || run.event@ == "schedule"@ || run.event@ == "workflow_dispatch"@),
            Workflow::Truth => run.name@ == "DAG and truth release"@
                && run.path@ == ".github/workflows/truth-release-publish.yml"@
                && (run.event@ == "workflow_run"@ || run.event@ == "schedule"@ || run.event@ == "workflow_dispatch"@),
        }),
{
    proof { empty_utf8(run.conclusion); }
    if key.run != run.key.run || key.number != run.key.number || !same(run.branch, "dev")
        || !same(run.repository, "the-omega-institute/trureturing") || !same(run.status, "completed")
        || run.conclusion.is_empty() {
        return Recovery::Ignore;
    }
    let historical = same(run.event, "schedule") || same(run.event, "workflow_dispatch");
    let authorized = match owner {
        Workflow::Cache => same(run.name, "Cache Release Publish")
            && same(run.path, ".github/workflows/cache-release-publish.yml") && (historical || same(run.event, "push")),
        Workflow::Truth => same(run.name, "DAG and truth release")
            && same(run.path, ".github/workflows/truth-release-publish.yml") && (historical || same(run.event, "workflow_run")),
    };
    if !authorized { Recovery::Ignore }
    else if let Some(id) = existing { Recovery::Update(id) }
    else { Recovery::CheckJobs }
}

pub open spec fn prefix(s: Seq<u8>, p: Seq<u8>) -> bool {
    s.len() > p.len() && forall|i: int| 0 <= i < p.len() ==> #[trigger] s[i] == p[i]
}

fn has_suffix_after(s: &[u8], p: &[u8]) -> (yes: bool)
    ensures yes == prefix(s@, p@),
{
    if s.len() <= p.len() { return false; }
    let mut i = 0;
    while i < p.len()
        invariant
            i <= p.len(), p.len() < s.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] s@[j] == p@[j],
        decreases p.len() - i,
    {
        if s[i] != p[i] { return false; }
        i += 1;
    }
    true
}

pub fn work(owner: Workflow, key: Attempt, job: Attempt, runner: u64, name: &str) -> (ok: bool)
    ensures ok == (key.run == job.run && key.number == job.number && runner > 0
        && match owner {
            Workflow::Cache => prefix(name.spec_bytes(), "publish / ".spec_bytes())
                && name@ != "publish / pin"@ && name@ != "publish / deployment / status"@,
            Workflow::Truth => name@ == "build"@ || name@ == "publish"@
                || name@ == "older-build"@ || name@ == "older-publish"@,
        }),
{
    if key.run != job.run || key.number != job.number || runner == 0 { return false; }
    match owner {
        Workflow::Cache => has_suffix_after(name.as_bytes(), "publish / ".as_bytes())
            && !same(name, "publish / pin") && !same(name, "publish / deployment / status"),
        Workflow::Truth => same(name, "build") || same(name, "publish")
            || same(name, "older-build") || same(name, "older-publish"),
    }
}

// An empty pin output denotes no start. Nonempty outputs are canonical
// positive decimal attempt numbers. Invalid prefixes remain invalid.
pub open spec fn marker_value(bytes: Seq<u8>, n: nat) -> int
    recommends n <= bytes.len(),
    decreases n,
{
    if n == 0 { 0 } else {
        let previous = marker_value(bytes, (n - 1) as nat);
        let digit = bytes[n - 1] as int - 48;
        let value = previous * 10 + digit;
        if previous < 0 || !(0 <= digit <= 9) || !(1 <= value <= 9007199254740991) {
            -1
        } else { value }
    }
}

// None rejects the handoff. Only a start in this exact attempt forbids allocation.
pub fn finish_guard(current: u64, marker: &[u8]) -> (guard: Option<bool>)
    ensures
        (guard == Some(true)) == (0 < current && marker_value(marker@, marker@.len()) == current),
        (guard == Some(false)) == (0 <= marker_value(marker@, marker@.len()) < current),
        guard.is_none() == (current == 0 || marker_value(marker@, marker@.len()) < 0
            || marker_value(marker@, marker@.len()) > current),
{
    let mut value = 0i64;
    let mut i = 0;
    while i < marker.len()
        invariant
            i <= marker.len(),
            -1 <= value <= 9007199254740991,
            value == marker_value(marker@, i as nat),
        decreases marker.len() - i,
    {
        let digit = marker[i] as i64 - 48;
        let next = value * 10 + digit;
        value = if value < 0 || !matches!(digit, 0..=9) || !matches!(next, 1..=9007199254740991) {
            -1
        } else { next };
        i += 1;
    }
    if current == 0 || value < 0 || value as u64 > current { None }
    else { Some(value as u64 == current) }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Action { Use(u64), Create, Reread, Conflict }

pub fn resolve(source: &str, pinned: &str, found: Option<u64>, create_blocked: bool) -> (action: Action)
    ensures
        (action == Action::Conflict) == (source@ != pinned@),
        (action is Use) == (source@ == pinned@ && found.is_some()),
        action is Use ==> action == Action::Use(found.unwrap()),
        (action == Action::Reread) == (source@ == pinned@ && found.is_none() && create_blocked),
        (action == Action::Create) == (source@ == pinned@ && found.is_none() && !create_blocked),
{
    if !same(source, pinned) { Action::Conflict }
    else if let Some(id) = found { Action::Use(id) }
    else if create_blocked { Action::Reread }
    else { Action::Create }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Fault { Permanent, Limited, Transient }

pub fn classify(code: u16, limit_hint: bool, success: bool, network: bool) -> (fault: Fault)
    ensures
        (fault == Fault::Limited) == (code == 429 || (code == 403 && limit_hint)),
        (fault == Fault::Transient) == ((!success && network && (code == 0 || 200 <= code < 300))
            || code == 500 || code == 502 || code == 503 || code == 504),
{
    if code == 429 || (code == 403 && limit_hint) { Fault::Limited }
    else if matches!(code, 500 | 502 | 503 | 504)
        || (!success && network && matches!(code, 0 | 200..=299)) { Fault::Transient }
    else { Fault::Permanent }
}

// A transient create or a known deployment rules out a new create on any
// subsequent retry, even when the listing temporarily loses the row.
pub fn block_create(known: bool, fault: Fault) -> (block: bool)
    ensures block == (known || fault == Fault::Transient),
{
    known || matches!(fault, Fault::Transient)
}

pub open spec fn delay(fault: Fault, round: u8, after: Option<u64>, reset: u64) -> int {
    let factor = if round == 0 { 1int } else if round == 1 { 2int } else { 4int };
    if fault == Fault::Limited {
        let wait = if after.is_some() { after.unwrap() as int } else { 60 * factor };
        if reset > wait { reset as int } else if wait < 1 { 1int } else { wait }
    } else { factor }
}

pub fn retry(fault: Fault, round: u8, elapsed_ms: u64, after: Option<u64>, reset: u64)
    -> (seconds: Option<u64>)
    ensures
        seconds.is_some() == (fault != Fault::Permanent && round < 3
            && elapsed_ms + 1000 * delay(fault, round, after, reset) < 3900000),
        seconds.is_some() ==> seconds.unwrap() == delay(fault, round, after, reset)
            && seconds.unwrap() > 0 && elapsed_ms + 1000 * seconds.unwrap() < 3900000,
{
    if matches!(fault, Fault::Permanent) || round >= 3 { return None; }
    let factor: u64 = if round == 0 { 1 } else if round == 1 { 2 } else { 4 };
    let wait = if matches!(fault, Fault::Limited) {
        let limit = match after { Some(value) => value, None => 60 * factor };
        if reset > limit { reset } else if limit == 0 { 1 } else { limit }
    } else { factor };
    if wait >= 3900 || elapsed_ms >= 3_900_000 - 1000 * wait { None } else { Some(wait) }
}

pub struct CleanupConfig<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    pub git_ref: &'a str,
    pub workflow: &'a str,
    pub job: &'a str,
}

pub struct CleanupContext<'a> {
    pub repository: &'a str,
    pub server: &'a str,
    pub git_ref: &'a str,
    pub protected: &'a str,
    pub event: &'a str,
    pub workflow_ref: &'a str,
    pub job: &'a str,
}

pub open spec fn repository_byte(b: u8) -> bool {
    48 <= b <= 57 || 65 <= b <= 90 || 97 <= b <= 122 || b == 45 || b == 46 || b == 95
}

pub open spec fn repository_component(name: &str) -> bool {
    let bytes = name.spec_bytes();
    bytes.len() > 0 && name@ != "."@ && name@ != ".."@
    && forall|i: int| 0 <= i < bytes.len() ==> repository_byte(#[trigger] bytes[i])
}

fn safe_repository_component(name: &str) -> (safe: bool)
    ensures safe == repository_component(name),
{
    let bytes = name.as_bytes();
    if bytes.len() == 0 || same(name, ".") || same(name, "..") { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant
            i <= bytes.len(), bytes@ == name.spec_bytes(),
            forall|j: int| 0 <= j < i ==> repository_byte(#[trigger] bytes@[j]),
        decreases bytes.len() - i,
    {
        if !matches!(bytes[i], 48..=57 | 65..=90 | 97..=122 | 45 | 46 | 95) {
            return false;
        }
        i += 1;
    }
    true
}

pub open spec fn workflow_filename(name: &str) -> bool {
    let bytes = name.spec_bytes();
    bytes.len() > 0 && name@ != "."@ && name@ != ".."@
    && forall|i: int| 0 <= i < bytes.len() ==> #[trigger] bytes[i] != 47 && bytes[i] != 92
}

fn is_workflow_filename(name: &str) -> (valid: bool)
    ensures valid == workflow_filename(name),
{
    let bytes = name.as_bytes();
    if bytes.len() == 0 || same(name, ".") || same(name, "..") { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant
            i <= bytes.len(), bytes@ == name.spec_bytes(),
            forall|j: int| 0 <= j < i ==> #[trigger] bytes@[j] != 47 && bytes@[j] != 92,
        decreases bytes.len() - i,
    {
        if matches!(bytes[i], 47 | 92) { return false; }
        i += 1;
    }
    true
}

pub open spec fn upload_part(value: Seq<u8>, start: int, part: Seq<u8>) -> bool {
    0 <= start && start + part.len() <= value.len()
    && forall|i: int| 0 <= i < part.len() ==> value[start + i] == #[trigger] part[i]
}

fn upload_part_end(value: &[u8], start: usize, part: &[u8]) -> (end: Option<usize>)
    ensures
        end.is_some() == upload_part(value@, start as int, part@),
        end.is_some() ==> end.unwrap() as int == start as int + part.len(),
{
    if start > value.len() || part.len() > value.len() - start { return None; }
    let mut i = 0;
    while i < part.len()
        invariant
            start + part.len() <= value.len(), i <= part.len(),
            forall|j: int| 0 <= j < i ==> value@[start + j] == #[trigger] part@[j],
        decreases part.len() - i,
    {
        if value[start + i] != part[i] { return None; }
        i += 1;
    }
    Some(start + part.len())
}

pub open spec fn upload_repository(value: Seq<u8>, owner: Seq<u8>, repo: Seq<u8>) -> bool {
    let slash = "/".spec_bytes();
    let name_start = owner.len() + slash.len();
    upload_part(value, 0, owner)
    && upload_part(value, owner.len() as int, slash)
    && upload_part(value, name_start as int, repo)
    && value.len() == name_start + repo.len()
}

fn matches_upload_repository(value: &[u8], owner: &[u8], repo: &[u8]) -> (matched: bool)
    ensures matched == upload_repository(value@, owner@, repo@),
{
    let Some(end) = upload_part_end(value, 0, owner) else { return false; };
    let Some(end) = upload_part_end(value, end, "/".as_bytes()) else { return false; };
    let Some(end) = upload_part_end(value, end, repo) else { return false; };
    end == value.len()
}

pub open spec fn upload_workflow_ref(
    value: Seq<u8>, repository: Seq<u8>, workflow: Seq<u8>, git_ref: Seq<u8>,
) -> bool {
    let directory = "/.github/workflows/".spec_bytes();
    let separator = "@".spec_bytes();
    let filename_start = repository.len() + directory.len();
    let separator_start = filename_start + workflow.len();
    let ref_start = separator_start + separator.len();
    upload_part(value, 0, repository)
    && upload_part(value, repository.len() as int, directory)
    && upload_part(value, filename_start as int, workflow)
    && upload_part(value, separator_start as int, separator)
    && upload_part(value, ref_start as int, git_ref)
    && value.len() == ref_start + git_ref.len()
}

fn matches_upload_workflow_ref(
    value: &[u8], repository: &[u8], workflow: &[u8], git_ref: &[u8],
) -> (matched: bool)
    ensures matched == upload_workflow_ref(value@, repository@, workflow@, git_ref@),
{
    let Some(end) = upload_part_end(value, 0, repository) else { return false; };
    let Some(end) = upload_part_end(value, end, "/.github/workflows/".as_bytes()) else { return false; };
    let Some(end) = upload_part_end(value, end, workflow) else { return false; };
    let Some(end) = upload_part_end(value, end, "@".as_bytes()) else { return false; };
    let Some(end) = upload_part_end(value, end, git_ref) else { return false; };
    end == value.len()
}

pub fn cleanup_allowed(config: &CleanupConfig, actual: &CleanupContext) -> (allowed: bool)
    ensures
        allowed == (repository_component(config.owner) && repository_component(config.repo)
            && upload_repository(actual.repository.spec_bytes(), config.owner.spec_bytes(), config.repo.spec_bytes())
            && actual.server@ == "https://github.com"@
            && prefix(config.git_ref.spec_bytes(), "refs/heads/".spec_bytes())
            && actual.git_ref@ == config.git_ref@
            && actual.protected@ == "true"@
            && actual.event@ == "schedule"@
            && workflow_filename(config.workflow)
            && upload_workflow_ref(actual.workflow_ref.spec_bytes(), actual.repository.spec_bytes(),
                config.workflow.spec_bytes(), config.git_ref.spec_bytes())
            && config.job.spec_bytes().len() > 0 && actual.job@ == config.job@),
{
    safe_repository_component(config.owner) && safe_repository_component(config.repo)
        && matches_upload_repository(actual.repository.as_bytes(), config.owner.as_bytes(), config.repo.as_bytes())
        && same(actual.server, "https://github.com")
        && has_suffix_after(config.git_ref.as_bytes(), "refs/heads/".as_bytes())
        && same(actual.git_ref, config.git_ref)
        && same(actual.protected, "true")
        && same(actual.event, "schedule")
        && is_workflow_filename(config.workflow)
        && matches_upload_workflow_ref(
            actual.workflow_ref.as_bytes(), actual.repository.as_bytes(),
            config.workflow.as_bytes(), config.git_ref.as_bytes(),
        )
        && config.job.as_bytes().len() > 0 && same(actual.job, config.job)
}

// Uploads to older releases can leave the parent release timestamp unchanged.
pub fn scan_release(id: u64, updated: i128, day_ago: i128, hour: u8) -> (scan: bool)
    ensures scan == (id > 0 && (updated >= day_ago || (id as int) % 24 == hour as int)),
{
    id > 0 && (updated >= day_ago || id % 24 == hour as u64)
}

pub struct Reservation<'a> {
    pub id: u64,
    pub name: &'a str,
    pub size: u64,
    pub state: &'a str,
    pub digestless: bool,
    pub login: &'a str,
    pub uploader: Option<u64>,
    pub created: &'a str,
    pub updated: &'a str,
    pub created_at: i128,
    pub updated_at: i128,
}

pub open spec fn stale_reservation(row: Reservation, cutoff: i128) -> bool {
    row.id > 0
        && row.name.spec_bytes().len() != 0
        && row.state@ == "starter"@
        && row.digestless
        && row.login@ == "github-actions[bot]"@
        && row.created_at <= row.updated_at <= cutoff
}

pub fn bot_upload(state: &str, digestless: bool, login: &str) -> (candidate: bool)
    ensures candidate == (state@ == "starter"@ && digestless && login@ == "github-actions[bot]"@),
{
    same(state, "starter") && digestless && same(login, "github-actions[bot]")
}

pub fn stale_upload(row: &Reservation, cutoff: i128) -> (stale: bool)
    ensures stale == stale_reservation(*row, cutoff),
{
    proof { empty_utf8(row.name); }
    row.id > 0
        && !row.name.is_empty()
        && bot_upload(row.state, row.digestless, row.login)
        && row.created_at <= row.updated_at
        && row.updated_at <= cutoff
}

// Resolve the uploader ID only if both observations still identify the same
// eligible reservation. None means that the required identity is unavailable.
pub fn may_remove(
    first: &Reservation,
    current: &Reservation,
    cutoff: i128,
    unique: bool,
    active: bool,
    expected: u64,
    observed: u64,
    mutable: bool,
) -> (remove: Option<bool>)
    ensures
        ({
        let eligible = unique && !active && expected > 0 && expected == observed && mutable
            && stale_reservation(*first, cutoff) && stale_reservation(*current, cutoff)
            && first.id == current.id && first.name@ == current.name@ && first.size == current.size
            && first.created@ == current.created@ && first.updated@ == current.updated@;
        &&& remove.is_none() == (eligible && (first.uploader.is_none() || current.uploader.is_none()))
        &&& (remove == Some(true)) == (eligible && first.uploader.is_some() && first.uploader == current.uploader)
        }),
{
    let eligible = unique
        && !active
        && expected > 0
        && expected == observed
        && mutable
        && stale_upload(first, cutoff)
        && stale_upload(current, cutoff)
        && first.id == current.id
        && same(first.name, current.name)
        && first.size == current.size
        && same(first.created, current.created)
        && same(first.updated, current.updated);
    if !eligible { return Some(false); }
    match (first.uploader, current.uploader) {
        (Some(a), Some(b)) => Some(a == b),
        _ => None,
    }
}

// The caller supplies the largest reported total and the count of distinct rows.
pub fn complete_inventory(pages: usize, total: u64, seen: usize) -> (complete: bool)
    ensures complete == (pages > 0 && total as int <= seen as int),
{
    pages > 0 && total as u128 <= seen as u128
}

pub fn possible_uploader(run: i128, job: i128, created: i128) -> (possible: bool)
    ensures possible == (run <= created && job <= created),
{
    run <= created && job <= created
}

}
