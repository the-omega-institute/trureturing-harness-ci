#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {
pub fn installed_report_inspector(
    fixed: bool,
    selectable: bool,
    driver_configured: bool,
) -> (installed: bool)
    ensures
        installed == (fixed || (selectable && !driver_configured)),
        fixed ==> installed,
        !fixed && driver_configured ==> !installed,
        !fixed && !driver_configured ==> installed == selectable,
{
    fixed || (selectable && !driver_configured)
}

pub enum CheckOutcome { Success, Timeout, Cancelled, Failure }

pub fn check_outcome(code: u8) -> (outcome: CheckOutcome)
    ensures
        (outcome is Success) == (code == 0),
        (outcome is Timeout) == (code == 124 || code == 137),
        (outcome is Cancelled) == (code == 130 || code == 143),
        (outcome is Failure) == (code != 0 && code != 124 && code != 137 && code != 130 && code != 143),
{
    match code {
        0 => CheckOutcome::Success,
        124 | 137 => CheckOutcome::Timeout,
        130 | 143 => CheckOutcome::Cancelled,
        _ => CheckOutcome::Failure,
    }
}

pub fn protected_only_exit(delta: bool, raw: u8) -> (normalized: u8)
    ensures normalized == (if delta && raw == 3 { 0u8 } else { raw }),
{
    if delta && raw == 3 { 0 } else { raw }
}

pub fn local_preparation_failure(lean: u8, dependencies: u8) -> (code: u8)
    ensures
        (code == 0) == (lean == 0 && dependencies == 0),
        lean != 0 ==> code == lean,
        lean == 0 ==> code == dependencies,
{
    if lean != 0 { lean } else { dependencies }
}

pub enum SourceStatus { NotApplicable, Accepted, Rejected, JudgeFailed, Infrastructure, Timeout, Cancelled }

// The caller supplies a completed source exit or a nonzero preparation/build exit.
pub fn prerequisite_status(judge_failed: bool, code: u8) -> (status: SourceStatus)
    requires judge_failed ==> code != 0,
    ensures
        !(status is NotApplicable),
        (status is Accepted) == (code == 0),
        (status is Rejected) == (!judge_failed && code == 1),
        (status is Timeout) == (code == 124 || code == 137),
        (status is Cancelled) == (code == 130 || code == 143),
        (status is JudgeFailed) == (judge_failed && code != 124 && code != 137 && code != 130 && code != 143),
        (status is Infrastructure) == (!judge_failed && code > 1 && code != 124 && code != 137 && code != 130 && code != 143),
{
    match check_outcome(code) {
        CheckOutcome::Success => SourceStatus::Accepted,
        CheckOutcome::Timeout => SourceStatus::Timeout,
        CheckOutcome::Cancelled => SourceStatus::Cancelled,
        CheckOutcome::Failure if judge_failed => SourceStatus::JudgeFailed,
        CheckOutcome::Failure if code == 1 => SourceStatus::Rejected,
        CheckOutcome::Failure => SourceStatus::Infrastructure,
    }
}

impl SourceStatus {
    pub fn allows_continuation(&self) -> (allowed: bool)
        ensures allowed == (self is NotApplicable || self is Accepted || self is JudgeFailed || self is Infrastructure),
    {
        matches!(self, SourceStatus::NotApplicable | SourceStatus::Accepted | SourceStatus::JudgeFailed | SourceStatus::Infrastructure)
    }
}

pub fn valid_unit_action(has_project: bool, has_command: bool) -> (valid: bool)
    ensures valid == (has_project != has_command),
{
    has_project != has_command
}

// ASCII letters, digits, and the shlex punctuation _@%+=:,./- pass through unquoted.
pub fn plain_recipe_byte(byte: u8) -> (plain: bool)
    ensures
        plain == ((0x30 <= byte <= 0x39) || (0x41 <= byte <= 0x5a) || (0x61 <= byte <= 0x7a)
            || byte == 0x5f || byte == 0x40 || byte == 0x25 || byte == 0x2b || byte == 0x3d
            || byte == 0x3a || byte == 0x2c || byte == 0x2e || byte == 0x2f || byte == 0x2d),
        plain ==> byte >= 0x25 && byte <= 0x7a && byte != 0x27,
{
    (0x30 <= byte && byte <= 0x39) || (0x41 <= byte && byte <= 0x5a)
        || (0x61 <= byte && byte <= 0x7a)
        || matches!(byte, 0x5f | 0x40 | 0x25 | 0x2b | 0x3d | 0x3a | 0x2c | 0x2e | 0x2f | 0x2d)
}

// The caller has found the reserved current section and parsed unique section and unit names.
pub fn unit_sections_agree(current_is_executable: bool, sections: usize, units: usize, all_present: bool) -> (valid: bool)
    ensures valid == (!current_is_executable && sections as int == units as int + 1 && all_present),
{
    !current_is_executable && sections > 0 && sections - 1 == units && all_present
}

fn byte_prefix(value: &[u8], prefix: &[u8]) -> (matched: bool)
    ensures matched == (prefix.len() <= value.len()
        && forall|j: int| 0 <= j < prefix.len() ==> #[trigger] value@[j] == prefix@[j]),
{
    if value.len() < prefix.len() { return false; }
    let mut index = 0;
    while index < prefix.len()
        invariant index <= prefix.len() <= value.len(),
            forall|j: int| 0 <= j < index ==> #[trigger] value@[j] == prefix@[j],
        decreases prefix.len() - index,
    {
        if value[index] != prefix[index] { return false; }
        index += 1;
    }
    true
}

pub fn filemap_actor_name(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && forall|i: int| 0 <= i < bytes@.len() ==>
        (65 <= #[trigger] bytes@[i] <= 90 || 97 <= bytes@[i] <= 122 ||
         (i > 0 && (48 <= bytes@[i] <= 57 || bytes@[i] == 45 || bytes@[i] == 46)))),
{
    if bytes.is_empty() { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==>
            (65 <= #[trigger] bytes@[j] <= 90 || 97 <= bytes@[j] <= 122 ||
             (j > 0 && (48 <= bytes@[j] <= 57 || bytes@[j] == 45 || bytes@[j] == 46))),
        decreases bytes.len() - i,
    {
        let byte = bytes[i];
        let letter = (65 <= byte && byte <= 90) || (97 <= byte && byte <= 122);
        let suffix = (48 <= byte && byte <= 57) || byte == 45 || byte == 46;
        if !letter && !(i > 0 && suffix) { return false; }
        i += 1;
    }
    true
}

pub fn tools_release_digest(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() == 64 && forall|i: int| 0 <= i < bytes@.len() ==>
        (48 <= #[trigger] bytes@[i] <= 57 || 97 <= bytes@[i] <= 102)),
{
    if bytes.len() != 64 { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), bytes.len() == 64, forall|j: int| 0 <= j < i ==>
            (48 <= #[trigger] bytes@[j] <= 57 || 97 <= bytes@[j] <= 102),
        decreases bytes.len() - i,
    {
        let byte = bytes[i];
        if !(48 <= byte && byte <= 57 || 97 <= byte && byte <= 102) { return false; }
        i += 1;
    }
    true
}

pub fn tools_archive_executable(mode: u32) -> (executable: bool)
    ensures executable == (mode & 0o100u32 != 0),
{
    mode & 0o100 != 0
}

pub fn tools_install_executable(mode: u32) -> (executable: bool)
    ensures executable == (mode & 0o111u32 != 0),
{
    mode & 0o111 != 0
}

pub fn canonical_manifest_lines(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && bytes@[bytes@.len() - 1] == 10
        && forall|i: int| 0 <= i < bytes@.len() ==> bytes@[i] != 13),
{
    if bytes.is_empty() || bytes[bytes.len() - 1] != 10 { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==> bytes@[j] != 13,
        decreases bytes.len() - i,
    {
        if bytes[i] == 13 { return false; }
        i += 1;
    }
    true
}

pub fn same_bytes(value: &[u8], expected: &[u8]) -> (same: bool)
    ensures same == (value@ == expected@),
{
    let same = value.len() == expected.len() && byte_prefix(value, expected);
    proof { if same { assert(value@ =~= expected@); } }
    same
}

pub fn selected_producer(owner: &[u8], requested: &[u8], disposition: &[u8], committed: &[u8]) -> (selected: bool)
    ensures selected == (owner@ == requested@ && committed.len() <= disposition.len()
        && forall|j: int| 0 <= j < committed.len() ==> #[trigger] disposition@[j] == committed@[j]),
{
    same_bytes(owner, requested) && byte_prefix(disposition, committed)
}

pub fn builds_lean(targets: usize, programs: usize) -> (builds: bool)
    ensures builds == (targets > 0 || programs > 0),
{
    targets != 0 || programs != 0
}

pub fn current_work(current: bool, report_scope: bool, delta_scope: bool) -> (plan: (bool, bool, bool))
    ensures
        plan.0 == (current && report_scope),
        plan.1 == (current && report_scope && delta_scope),
        !plan.0 ==> !plan.1,
        plan.2 == (current && delta_scope),
{
    let report = current && report_scope;
    let source_delta = current && delta_scope;
    (report, report && source_delta, source_delta)
}
}

verus! {
// Each declared name was unique and resolved in the supplied map.
pub fn complete_snapshot(declared: usize, supplied: usize) -> (valid: bool)
    ensures valid <==> supplied == declared,
{
    supplied == declared
}

pub fn link_covered(count: usize) -> (valid: bool)
    ensures valid <==> count == 1,
{
    count == 1
}

pub fn plain_directory(file: bool, populated: bool, has_link: bool) -> (valid: bool)
    ensures valid <==> !file && populated && !has_link,
{
    !file && populated && !has_link
}

pub fn filemap_scope_valid(has_paths: bool, actors: bool) -> (valid: bool)
    ensures valid <==> has_paths || actors
{
    has_paths || actors
}

pub fn filemap_scope_inventory(has_paths: bool, inventory: bool) -> (whole_tree: bool)
    ensures whole_tree <==> !has_paths || inventory
{
    !has_paths || inventory
}

pub fn filemap_scope_generated(whole_tree: bool, selected: bool, related: bool) -> (inspect: bool)
    ensures
        whole_tree ==> inspect,
        !whole_tree ==> (inspect <==> selected || related),
{
    whole_tree || selected || related
}

pub fn filemap_population(local: bool, report: bool, reg: bool, populated: bool) -> (finding: bool)
    ensures finding == (!local && !report && !reg && !populated),
{
    !local && !report && !reg && !populated
}

pub fn filemap_mode_finding(present: bool, equal: bool) -> (finding: bool)
    ensures finding == (!present || !equal),
{
    !present || !equal
}

pub fn filemap_run_local_tracked(local: bool, indexed: bool) -> (finding: bool)
    ensures finding == (local && indexed),
{
    local && indexed
}

pub fn filemap_stale_generated(present: bool, local: bool, clean_join: bool) -> (finding: bool)
    ensures finding == !(present || (local && clean_join)),
{
    !(present || (local && clean_join))
}

pub fn filemap_data_residence(tools: bool, tests: bool, data: bool, marked: bool, released: bool) -> (finding: bool)
    ensures finding == (tools && data && !(tests || marked || released)),
{
    tools && !tests && data && !marked && !released
}

pub struct RegistryRoles {
    pub consumer: bool,
    pub data_verifier: bool,
}

pub fn filemap_registry_roles(loaded: bool, loader: bool, checker: bool) -> (roles: RegistryRoles)
    ensures roles.consumer == (loaded && (loader || checker)),
            roles.data_verifier == (loaded && loader),
{
    RegistryRoles { consumer: loaded && (loader || checker), data_verifier: loaded && loader }
}

pub fn filemap_headroom_data(disposition: &str, unlinked: bool, verifies: bool) -> (eligible: bool)
    ensures eligible == (disposition.spec_bytes() == "committed-source".spec_bytes() && unlinked && verifies),
{
    same_bytes(disposition.as_bytes(), "committed-source".as_bytes()) && unlinked && verifies
}

pub fn filemap_headroom_declared(declaration: bool, profile: bool) -> (read: bool)
    ensures read == (declaration && profile),
{
    declaration && profile
}

pub fn filemap_headroom_pinned(version: Option<&str>) -> (pinned: bool)
    ensures pinned == (version.is_some() && version.unwrap()@.len() > 0),
{
    match version {
        Some(value) => !value.is_empty(),
        None => false,
    }
}

pub fn filemap_headroom_census(path: &str) -> (selected: Option<&'static str>)
    ensures
        selected.is_some() == (path.spec_bytes() == "Meta/headroom-input.rows.json".spec_bytes()
            || path.spec_bytes() == "Meta/headroom-input.json.gz".spec_bytes()),
        selected.is_some() ==> selected.unwrap().spec_bytes() == path.spec_bytes(),
{
    if same_bytes(path.as_bytes(), "Meta/headroom-input.rows.json".as_bytes()) {
        Some("Meta/headroom-input.rows.json")
    } else if same_bytes(path.as_bytes(), "Meta/headroom-input.json.gz".as_bytes()) {
        Some("Meta/headroom-input.json.gz")
    } else {
        None
    }
}

// Both commands must exit normally with code zero before consuming the next input.
pub fn filemap_headroom_success(code: Option<i32>) -> (proceed: bool)
    ensures proceed == (code == Some(0i32)),
{
    matches!(code, Some(0))
}

// A directory heading must occupy a whole line. A bare CR at EOF is data.
pub open spec fn headroom_line(bytes: Seq<u8>, start: int, heading: Seq<u8>) -> bool {
    let end = start + heading.len();
    &&& 0 <= start < bytes.len()
    &&& start == 0 || bytes[start - 1] == 10
    &&& end <= bytes.len()
    &&& forall|j: int| 0 <= j < heading.len() ==> #[trigger] bytes[start + j] == heading[j]
    &&& end == bytes.len() || bytes[end] == 10
        || (end + 1 < bytes.len() && bytes[end] == 13 && bytes[end + 1] == 10)
}

fn headroom_line_at(bytes: &[u8], start: usize, heading: &[u8]) -> (found: bool)
    requires start < bytes.len(),
    ensures found == headroom_line(bytes@, start as int, heading@),
{
    if (start > 0 && bytes[start - 1] != 10) || heading.len() > bytes.len() - start {
        return false;
    }
    let end = start + heading.len();
    let mut j = 0;
    while j < heading.len()
        invariant
            j <= heading.len(), start + heading.len() <= bytes.len(),
            forall|k: int| 0 <= k < j ==> #[trigger] bytes@[start + k] == heading@[k],
        decreases heading.len() - j,
    {
        if bytes[start + j] != heading[j] { return false; }
        j += 1;
    }
    end == bytes.len() || bytes[end] == 10
        || (end + 1 < bytes.len() && bytes[end] == 13 && bytes[end + 1] == 10)
}

pub fn filemap_headroom_report(report: &str) -> (valid: bool)
    ensures valid == ({
        let bytes = report.spec_bytes();
        let prefix = "rev=HEAD  行数硬线=".spec_bytes();
        let heading = "--- 目录(按余量升序) ---".spec_bytes();
        &&& prefix.len() <= bytes.len()
        &&& forall|j: int| 0 <= j < prefix.len() ==> #[trigger] bytes[j] == prefix[j]
        &&& exists|i: int| #[trigger] headroom_line(bytes, i, heading)
    }),
{
    byte_prefix(report.as_bytes(), "rev=HEAD  行数硬线=".as_bytes())
        && headroom_has_line(report.as_bytes(), "--- 目录(按余量升序) ---".as_bytes())
}

fn headroom_has_line(bytes: &[u8], heading: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| #[trigger] headroom_line(bytes@, i, heading@)),
{
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(),
            forall|k: int| 0 <= k < i ==> !#[trigger] headroom_line(bytes@, k, heading@),
        decreases bytes.len() - i,
    {
        if headroom_line_at(bytes, i, heading) { return true; }
        i += 1;
    }
    false
}

// Keep a rejected path for diagnostics only. It cannot authorize either registry role.
pub fn filemap_verified_headroom(counts: Option<&'static str>, verified: bool) -> (selected: Option<&'static str>)
    ensures
        selected.is_some() == (verified && counts.is_some()),
        selected.is_some() ==> selected.unwrap().spec_bytes() == counts.unwrap().spec_bytes(),
{
    if verified { counts } else { None }
}

pub fn filemap_headroom_roles(verified_census: &str, path: &str, name: &str) -> (roles: RegistryRoles)
    ensures roles.consumer == (
                (verified_census.spec_bytes() == "Meta/headroom-input.rows.json".spec_bytes()
                    || verified_census.spec_bytes() == "Meta/headroom-input.json.gz".spec_bytes())
                && name.spec_bytes() == "trureturing-tool-headroom".spec_bytes()
                && (path.spec_bytes() == "Meta/headroom-input.json".spec_bytes()
                    || path.spec_bytes() == verified_census.spec_bytes())),
            roles.data_verifier == roles.consumer,
{
    let known = filemap_headroom_census(verified_census).is_some();
    let accepted = known && same_bytes(name.as_bytes(), "trureturing-tool-headroom".as_bytes())
        && (same_bytes(path.as_bytes(), "Meta/headroom-input.json".as_bytes())
            || same_bytes(path.as_bytes(), verified_census.as_bytes()));
    RegistryRoles { consumer: accepted, data_verifier: accepted }
}

pub fn filemap_admission_roles(observed: bool, name: &str) -> (roles: RegistryRoles)
    ensures roles.consumer == (observed && name.spec_bytes() == "ProtectedSourceRuleBuildInputs".spec_bytes()),
            roles.data_verifier == (observed && name.spec_bytes() == "trureturing-admission".spec_bytes()),
{
    RegistryRoles {
        consumer: observed && same_bytes(name.as_bytes(), "ProtectedSourceRuleBuildInputs".as_bytes()),
        data_verifier: observed && same_bytes(name.as_bytes(), "trureturing-admission".as_bytes()),
    }
}

pub fn filemap_admission_reader_roles(yaml: bool, materials: bool, path: &str, name: &str) -> (roles: RegistryRoles)
    ensures roles.consumer == (materials && path.spec_bytes() == "Meta/ci-checks.json".spec_bytes()
                && name.spec_bytes() == "RegisteredCheckMaterials".spec_bytes()),
            roles.data_verifier == (roles.consumer || (yaml && path.spec_bytes() == "Library/queries.yaml".spec_bytes()
                && name.spec_bytes() == "YamlSubsetParser".spec_bytes())),
{
    let registration = materials && same_bytes(path.as_bytes(), "Meta/ci-checks.json".as_bytes())
        && same_bytes(name.as_bytes(), "RegisteredCheckMaterials".as_bytes());
    let queries = yaml && same_bytes(path.as_bytes(), "Library/queries.yaml".as_bytes())
        && same_bytes(name.as_bytes(), "YamlSubsetParser".as_bytes());
    RegistryRoles { consumer: registration, data_verifier: registration || queries }
}

pub fn filemap_gate_authority_roles(observed: bool, name: &str) -> (roles: RegistryRoles)
    ensures roles.consumer == (observed && name.spec_bytes() == "GateAuthorityRootCatalogLoader".spec_bytes()),
            roles.data_verifier == (observed && name.spec_bytes() == "trureturing-admission".spec_bytes()),
{
    RegistryRoles {
        consumer: observed && same_bytes(name.as_bytes(), "GateAuthorityRootCatalogLoader".as_bytes()),
        data_verifier: observed && same_bytes(name.as_bytes(), "trureturing-admission".as_bytes()),
    }
}

pub fn filemap_scribe_report_role(
    observed: bool, judge_data: bool, committed: bool, path: &str, name: &str, field: &str,
) -> (resolved: bool)
    ensures resolved == (observed && judge_data && committed
        && (path.spec_bytes() == "Meta/ReportProducers/scribe-content.json".spec_bytes()
            || path.spec_bytes() == "Meta/ReportProducers/scribe-published-inputs.json".spec_bytes())
        && ((name.spec_bytes() == "ReportProducerScope".spec_bytes() && field.spec_bytes() == "verified_by".spec_bytes())
            || (name.spec_bytes() == "StatementProjectionReconciliation".spec_bytes() && field.spec_bytes() == "consumed_by".spec_bytes()))),
{
    observed && judge_data && committed
        && (same_bytes(path.as_bytes(), "Meta/ReportProducers/scribe-content.json".as_bytes())
            || same_bytes(path.as_bytes(), "Meta/ReportProducers/scribe-published-inputs.json".as_bytes()))
        && ((same_bytes(name.as_bytes(), "ReportProducerScope".as_bytes()) && same_bytes(field.as_bytes(), "verified_by".as_bytes()))
            || (same_bytes(name.as_bytes(), "StatementProjectionReconciliation".as_bytes()) && same_bytes(field.as_bytes(), "consumed_by".as_bytes())))
}

/// None denotes an absent path. A present file with no declaration has Some(0).
pub fn filemap_omega_path_rejected(
    in_scope: bool, matches: Option<usize>, pattern: &str, data: bool, judge: bool, verified: bool,
) -> (rejected: bool)
    ensures rejected == (in_scope && matches.is_some() && !(matches.unwrap() == 1
        && pattern.spec_bytes() == "Meta/omegamath-release.json".spec_bytes()
        && data && judge && verified)),
{
    match matches {
        None => false,
        Some(count) => in_scope && (count != 1 || !data || !judge || !verified
            || !same_bytes(pattern.as_bytes(), "Meta/omegamath-release.json".as_bytes())),
    }
}

pub fn filemap_omega_registration(
    disposition: &str, unlinked: bool, verifiers: &[String], profile: bool,
) -> (selected: bool)
    ensures selected == (disposition.spec_bytes() == "committed-source".spec_bytes()
        && unlinked && profile && verifiers@.len() == 1
        && vstd::utf8::encode_utf8(verifiers@[0]@) == "OmegaMathRelease".spec_bytes()),
{
    if !profile || !unlinked || verifiers.len() != 1 { return false; }
    let verifier = verifiers[0].as_str();
    same_bytes(verifier.as_bytes(), "OmegaMathRelease".as_bytes())
        && same_bytes(disposition.as_bytes(), "committed-source".as_bytes())
}

pub struct OmegaProfile {
    pub version: Vec<u8>,
    pub program: Vec<u8>,
    pub url: Vec<u8>,
    pub checksum: Vec<u8>,
    pub canonical: Vec<u8>,
    pub issued: Vec<u8>,
}

impl OmegaProfile {
    pub open spec fn pinned(self) -> bool {
        self.version@ == "0.1.0-alpha.1".spec_bytes()
        && self.program@ == "trureturing-omega-release".spec_bytes()
        && self.url@ == self.canonical@
        && self.checksum@ == "sha256:".spec_bytes() + self.issued@
        && self.issued@.len() == 64
        && forall|i: int| 0 <= i < self.issued@.len() ==>
            (48 <= #[trigger] self.issued@[i] <= 57 || 97 <= self.issued@[i] <= 102)
    }
}

/// Neither callback supplies a verdict. A failed observation retains its error.
pub fn filemap_omega_selection<P, F>(registered: bool, profile: P, installed: F) -> (result: Result<bool, String>)
    where P: FnOnce() -> Result<OmegaProfile, String>,
          F: FnOnce() -> Result<Option<Vec<u8>>, String>,
    requires
        registered ==> profile.requires(()),
        registered && (exists|p: OmegaProfile| #[trigger] profile.ensures((), Ok(p)) && p.pinned())
            ==> installed.requires(()),
    ensures
        if !registered { result == Ok::<bool, String>(false) } else {
            exists|pin: Result<OmegaProfile, String>| #[trigger] profile.ensures((), pin) && match pin {
                Err(e) => result == Err::<bool, String>(e),
                Ok(p) => if !p.pinned() { result == Ok::<bool, String>(false) } else {
                    exists|read: Result<Option<Vec<u8>>, String>| #[trigger] installed.ensures((), read)
                        && result == match read {
                            Err(e) => Err(e),
                            Ok(None) => Ok(false),
                            Ok(Some(digest)) => Ok(digest@ == p.issued@),
                        }
                },
            }
        },
{
    if !registered { return Ok(false); }
    let p = profile()?;
    let algorithm = "sha256:".as_bytes();
    if p.checksum.len() < algorithm.len() { return Ok(false); }
    let (prefix, digest) = p.checksum.as_slice().split_at(algorithm.len());
    proof {
        assert(p.checksum@ =~= prefix@ + digest@);
        if p.checksum@ == algorithm@ + p.issued@ {
            assert(prefix@ =~= algorithm@);
            assert(digest@ =~= p.issued@);
        }
    }
    if !same_bytes(prefix, algorithm) || !filemap_issued_runtime_pin(
        same_bytes(p.version.as_slice(), "0.1.0-alpha.1".as_bytes()),
        same_bytes(p.program.as_slice(), "trureturing-omega-release".as_bytes()),
        same_bytes(p.url.as_slice(), p.canonical.as_slice()),
        digest, p.issued.as_slice(),
    ) {
        return Ok(false);
    }
    match installed() {
        Err(e) => Err(e),
        Ok(None) => Ok(false),
        Ok(Some(digest)) => Ok(same_bytes(digest.as_slice(), p.issued.as_slice())),
    }
}

pub fn filemap_omega_installed<F: FnOnce() -> Result<Option<Vec<u8>>, String>>(
    version: &[u8], read: F,
) -> (result: Result<Option<Vec<u8>>, String>)
    requires version@ == "0.1.0-alpha.1".spec_bytes() ==> read.requires(()),
    ensures if version@ == "0.1.0-alpha.1".spec_bytes() { read.ensures((), result) } else { result == Ok::<Option<Vec<u8>>, String>(None) },
{
    if same_bytes(version, "0.1.0-alpha.1".as_bytes()) { read() } else { Ok(None) }
}

pub enum DataVerifier { Resolved, Rule, Dangling }

pub fn filemap_data_verifier(
    path: &str, name: &str, omega: bool, available: bool, rule: bool,
) -> (status: DataVerifier)
    ensures
        (status is Resolved) == (if path.spec_bytes() == "Meta/omegamath-release.json".spec_bytes() {
            omega && name.spec_bytes() == "OmegaMathRelease".spec_bytes()
        } else { available }),
        (status is Rule) == (path.spec_bytes() != "Meta/omegamath-release.json".spec_bytes() && !available && rule),
        (status is Dangling) == (!(status is Resolved) && !(status is Rule)),
{
    if same_bytes(path.as_bytes(), "Meta/omegamath-release.json".as_bytes()) {
        if omega && same_bytes(name.as_bytes(), "OmegaMathRelease".as_bytes()) {
            DataVerifier::Resolved
        } else { DataVerifier::Dangling }
    } else if available {
        DataVerifier::Resolved
    } else if rule {
        DataVerifier::Rule
    } else { DataVerifier::Dangling }
}

pub fn filemap_executable_path(path: &[u8], program: &[u8]) -> (valid: bool)
    ensures valid == (0 < program@.len() < path@.len() && path@[0] == 47 &&
        path@[path@.len() - program@.len() - 1] == 47 &&
        path@.subrange(path@.len() - program@.len(), path@.len() as int) == program@),
{
    if program.is_empty() || path.len() <= program.len() || path[0] != 47 { return false; }
    let start = path.len() - program.len();
    path[start - 1] == 47 && same_bytes(path.split_at(start).1, program)
}

pub fn filemap_registered_verifier(validated: bool, same_registry: bool, contract_role: bool) -> (resolved: bool)
    ensures resolved == (validated && same_registry && contract_role),
{
    validated && same_registry && contract_role
}

/// Only the public build profile selects the native Lake archive layout.
/// The archive lookup and the extracted executable must also match the release.
pub fn filemap_native_lake(profile: &str, version: &str) -> (lake: bool)
    ensures lake == (profile.spec_bytes() == "Meta/lean-build-workspace/mise.toml".spec_bytes()
        && version.spec_bytes() == "0.1.0-alpha.1.pr.1114".spec_bytes()),
{
    same_bytes(profile.as_bytes(), "Meta/lean-build-workspace/mise.toml".as_bytes())
        && same_bytes(version.as_bytes(), "0.1.0-alpha.1.pr.1114".as_bytes())
}

/// Authenticate a release row only as a complete identity.
pub fn filemap_workspace_release(
    version: &str, platform: &str, archive: &str,
    row_version: &str, row_platform: &str, row_archive: &str,
) -> (accepted: bool)
    ensures accepted == (version.spec_bytes() == row_version.spec_bytes()
        && platform.spec_bytes() == row_platform.spec_bytes()
        && archive.spec_bytes() == row_archive.spec_bytes()),
{
    same_bytes(version.as_bytes(), row_version.as_bytes())
        && same_bytes(platform.as_bytes(), row_platform.as_bytes())
        && same_bytes(archive.as_bytes(), row_archive.as_bytes())
}

pub fn filemap_scoped_lean_runtime_pin(fixed: bool, layout: bool, canonical: bool, digest: &[u8]) -> (valid: bool)
    ensures valid == (fixed && layout && canonical && digest@.len() == 64
        && forall|i: int| 0 <= i < digest@.len() ==>
            (48 <= #[trigger] digest@[i] <= 57 || 97 <= digest@[i] <= 102)),
{
    fixed && layout && canonical && tools_release_digest(digest)
}

/// The transport facts come from the selected mise profile and the release archive receipt.
pub fn filemap_issued_runtime_pin(fixed: bool, layout: bool, canonical: bool, digest: &[u8], issued: &[u8]) -> (valid: bool)
    ensures valid == (fixed && layout && canonical && digest@ == issued@ && digest@.len() == 64 &&
        (forall|i: int| 0 <= i < digest@.len() ==>
            (48 <= #[trigger] digest@[i] <= 57 || 97 <= digest@[i] <= 102))),
{
    filemap_scoped_lean_runtime_pin(fixed, layout, canonical, digest) && same_bytes(digest, issued)
}

/// A reissue keeps the original profile's input selection. Compare the complete identity.
pub fn filemap_profile_identity(value: &str, original: &str, reissued: &str) -> (accepted: bool)
    ensures accepted == (value.spec_bytes() == original.spec_bytes()
        || value.spec_bytes() == reissued.spec_bytes()),
{
    same_bytes(value.as_bytes(), original.as_bytes()) || same_bytes(value.as_bytes(), reissued.as_bytes())
}

pub fn filemap_deposit_binding(source: bool, executable: bool) -> (eligible: bool)
    ensures eligible == ((source && !executable) || (!source && executable)),
{
    source != executable
}

/// The profile outlives the old source pattern. Ambiguous or non-program matches are invalid.
pub fn filemap_deposit_registration(profile_registered: bool, source_count: usize, program: bool) -> (eligible: bool)
    ensures eligible == (profile_registered && (source_count == 0 || (source_count == 1 && program))),
{
    profile_registered && (source_count == 0 || (source_count == 1 && program))
}

pub fn filemap_deposit_consumer(observed: bool, content_data: bool, frozen_state: bool, name: &str, field: &str) -> (selected: bool)
    ensures selected == (observed && content_data && frozen_state
        && name.spec_bytes() == "DagLedgerAlignWriter".spec_bytes()
        && field.spec_bytes() == "consumed_by".spec_bytes()),
{
    observed && content_data && frozen_state
        && same_bytes(name.as_bytes(), "DagLedgerAlignWriter".as_bytes())
        && same_bytes(field.as_bytes(), "consumed_by".as_bytes())
}

/// An issued executable contributes material only to its registered program and requested scope.
pub fn filemap_issued_program_in_scope(registered: bool, in_scope: bool) -> (include: bool)
    ensures include == (registered && in_scope),
{
    registered && in_scope
}

pub fn filemap_package_source_selected(aggregate: bool, live: bool) -> (selected: bool)
    ensures selected == (!aggregate && !live),
{
    !aggregate && !live
}

/// The reader checks regular-file type and mode before supplying bytes or digest text.
pub fn filemap_workspace_input(
    claimed: bool, installed: Option<&[u8]>, issued: &[u8],
) -> (usable: bool)
    ensures usable == (!claimed && match installed {
        Some(value) => value@ == issued@,
        None => true,
    }),
{
    !claimed && match installed {
        Some(value) => same_bytes(value, issued),
        None => true,
    }
}

pub fn filemap_scoped_lean_verifier(
    verified_program: bool, inspector: bool, content_data: bool, committed: bool, lean_consumer: bool,
    pattern: &str, verifier: &str,
) -> (resolved: bool)
    ensures resolved == (content_data && committed && lean_consumer
        && ((verified_program && verifier.spec_bytes() == "lean-build".spec_bytes())
            || (inspector && verifier.spec_bytes() == "lean-inspector".spec_bytes()))
        && (pattern.spec_bytes() == "Reg/Catalogs/**/*.lean".spec_bytes()
            || pattern.spec_bytes() == "Reg/D5/**/*.lean".spec_bytes()
            || pattern.spec_bytes() == "Reg/Support/**/*.lean".spec_bytes())),
{
    content_data && committed && lean_consumer
        && ((verified_program && same_bytes(verifier.as_bytes(), "lean-build".as_bytes()))
            || (inspector && same_bytes(verifier.as_bytes(), "lean-inspector".as_bytes())))
        && (same_bytes(pattern.as_bytes(), "Reg/Catalogs/**/*.lean".as_bytes())
            || same_bytes(pattern.as_bytes(), "Reg/D5/**/*.lean".as_bytes())
            || same_bytes(pattern.as_bytes(), "Reg/Support/**/*.lean".as_bytes()))
}

pub fn filemap_lean_report_verifier(
    observed: bool, judge_data: bool, committed: bool, inspector_consumer: bool,
    pattern: &str, verifier: &str,
) -> (resolved: bool)
    ensures resolved == (observed && judge_data && committed && inspector_consumer
        && pattern.spec_bytes() == "lean-report-inputs.json".spec_bytes()
        && verifier.spec_bytes() == "LeanReportSelection".spec_bytes()),
{
    observed && judge_data && committed && inspector_consumer
        && same_bytes(pattern.as_bytes(), "lean-report-inputs.json".as_bytes())
        && same_bytes(verifier.as_bytes(), "LeanReportSelection".as_bytes())
}

pub fn filemap_projection_role(emitter: bool, loaded_input: bool, consumer: bool, projection: bool, writer_or_verifier: bool) -> (resolved: bool)
    ensures resolved == (emitter && ((loaded_input && consumer) || (projection && writer_or_verifier))),
{
    emitter && ((loaded_input && consumer) || (projection && writer_or_verifier))
}

pub fn filemap_scribe_generated_role(
    release: bool, sdk: bool, pattern: &str, generated: bool, disposition: &str, actor: &str, field: &str,
) -> (resolved: bool)
    ensures resolved == (generated
        && disposition.spec_bytes() == "run-local".spec_bytes()
        && ((release && pattern.spec_bytes() == "Generated/scribe-release/**".spec_bytes()
                && actor.spec_bytes() == "ScribeReleaseCommands".spec_bytes())
            || (sdk && pattern.spec_bytes() == "build/scribe-sdk/**".spec_bytes()
                && actor.spec_bytes() == "ScribeSdkAdmission".spec_bytes()))
        && (field.spec_bytes() == "produced_by".spec_bytes()
            || field.spec_bytes() == "consumed_by".spec_bytes()
            || field.spec_bytes() == "verified_by".spec_bytes())),
{
    let release_directory = release
        && same_bytes(pattern.as_bytes(), "Generated/scribe-release/**".as_bytes())
        && same_bytes(actor.as_bytes(), "ScribeReleaseCommands".as_bytes());
    let sdk_directory = sdk
        && same_bytes(pattern.as_bytes(), "build/scribe-sdk/**".as_bytes())
        && same_bytes(actor.as_bytes(), "ScribeSdkAdmission".as_bytes());
    generated && same_bytes(disposition.as_bytes(), "run-local".as_bytes())
        && (release_directory || sdk_directory)
        && (same_bytes(field.as_bytes(), "produced_by".as_bytes())
            || same_bytes(field.as_bytes(), "consumed_by".as_bytes())
            || same_bytes(field.as_bytes(), "verified_by".as_bytes()))
}

pub fn filemap_scribe_fetch_role(
    binding: bool, pattern: &str, generated: bool, disposition: &str, actor: &str, field: &str,
    fallback: bool,
) -> (resolved: bool)
    ensures resolved == (if binding && generated
        && pattern.spec_bytes() == "Generated/scribe-resources/**".spec_bytes()
        && disposition.spec_bytes() == "run-local".spec_bytes()
        && actor.spec_bytes() == "trureturing-scribe-fetch".spec_bytes() {
            field.spec_bytes() == "produced_by".spec_bytes() || field.spec_bytes() == "verified_by".spec_bytes()
        } else if binding && generated
            && pattern.spec_bytes() == "Generated/scribe-resources/**".spec_bytes()
            && disposition.spec_bytes() == "run-local".spec_bytes()
            && actor.spec_bytes() == "ScribeResourceCommands".spec_bytes() {
            field.spec_bytes() == "consumed_by".spec_bytes() || field.spec_bytes() == "verified_by".spec_bytes()
        } else { fallback }),
{
    if !binding || !generated
        || !same_bytes(pattern.as_bytes(), "Generated/scribe-resources/**".as_bytes())
        || !same_bytes(disposition.as_bytes(), "run-local".as_bytes()) {
        return fallback;
    }
    if same_bytes(actor.as_bytes(), "trureturing-scribe-fetch".as_bytes()) {
        same_bytes(field.as_bytes(), "produced_by".as_bytes())
            || same_bytes(field.as_bytes(), "verified_by".as_bytes())
    } else if same_bytes(actor.as_bytes(), "ScribeResourceCommands".as_bytes()) {
        same_bytes(field.as_bytes(), "consumed_by".as_bytes())
            || same_bytes(field.as_bytes(), "verified_by".as_bytes())
    } else {
        fallback
    }
}

pub fn filemap_actor_resolves(word: bool, declared: bool, descriptor: bool, ledger_rule: bool) -> (resolved: bool)
    ensures resolved == (word || declared || descriptor || ledger_rule),
{
    word || declared || descriptor || ledger_rule
}

pub fn filemap_data_dependency(data: bool, policy: bool, machine: bool) -> (inspect: bool)
    ensures inspect == (data && !policy && machine),
{
    data && !policy && machine
}
}

verus! {
pub fn registered_material_selected(included: bool, excluded: bool) -> (selected: bool)
    ensures selected == (included && !excluded),
{
    included && !excluded
}

pub enum Registration { External, MissingReport, Missing, Unique, Ambiguous }

pub fn filemap_registration(
    experiment: bool, report: bool, entrypoint: bool, markdown_license: bool,
    text: bool, notice_or_license: bool, count: usize,
) -> (result: Registration)
    ensures
        (result is External) == (experiment || (report && !entrypoint && !markdown_license && !(text && notice_or_license))),
        !(result is External) ==> ((result is MissingReport) == (count == 0 && report)),
        !(result is External) ==> ((result is Missing) == (count == 0 && !report)),
        !(result is External) ==> ((result is Unique) == (count == 1)),
        !(result is External) ==> ((result is Ambiguous) == (count > 1)),
{
    if experiment || (report && !entrypoint && !markdown_license && !(text && notice_or_license)) {
        Registration::External
    } else if count == 0 {
        if report { Registration::MissingReport } else { Registration::Missing }
    } else if count == 1 {
        Registration::Unique
    } else {
        Registration::Ambiguous
    }
}

pub fn coordinate_segment(bytes: &[u8], camel: bool) -> (valid: bool)
    ensures valid == (bytes@.len() > 0
        && (camel ==> 65 <= bytes@[0] <= 90)
        && !(bytes@.len() == 1 && bytes@[0] == 46)
        && !(bytes@.len() == 2 && bytes@[0] == 46 && bytes@[1] == 46)
        && forall|i: int| 0 <= i < bytes@.len() ==>
            (65 <= #[trigger] bytes@[i] <= 90 || 97 <= bytes@[i] <= 122 || 48 <= bytes@[i] <= 57
             || (!camel && (bytes@[i] == 95 || bytes@[i] == 46 || bytes@[i] == 45)))),
{
    if bytes.is_empty() || (camel && (bytes[0] < 65 || bytes[0] > 90))
        || (bytes.len() == 1 && bytes[0] == 46)
        || (bytes.len() == 2 && bytes[0] == 46 && bytes[1] == 46) {
        return false;
    }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==>
            (65 <= #[trigger] bytes@[j] <= 90 || 97 <= bytes@[j] <= 122 || 48 <= bytes@[j] <= 57
             || (!camel && (bytes@[j] == 95 || bytes@[j] == 46 || bytes@[j] == 45))),
        decreases bytes.len() - i,
    {
        let b = bytes[i];
        if !((65 <= b && b <= 90) || (97 <= b && b <= 122) || (48 <= b && b <= 57)
            || (!camel && (b == 95 || b == 46 || b == 45))) { return false; }
        i += 1;
    }
    true
}

pub enum EvidenceScope { Experiments, Kernels, Special, Formal, Invalid }

pub fn evidence_scope(
    depth: usize, experiments: bool, kernels: bool, special: bool, controlled: bool,
) -> (scope: EvidenceScope)
    ensures
        (scope is Experiments) == (depth == 2 && experiments),
        (scope is Kernels) == (depth == 2 && !experiments && kernels),
        (scope is Special) == (depth == 2 && !experiments && !kernels && special),
        (scope is Formal) == (depth >= 3 && controlled),
        (scope is Invalid) == !(depth == 2 && (experiments || kernels || special) || depth >= 3 && controlled),
{
    if depth == 2 && experiments { EvidenceScope::Experiments }
    else if depth == 2 && kernels { EvidenceScope::Kernels }
    else if depth == 2 && special { EvidenceScope::Special }
    else if depth >= 3 && controlled { EvidenceScope::Formal }
    else { EvidenceScope::Invalid }
}

pub fn filemap_exact_entry(root: bool, charter: bool, exact: bool) -> (finding: bool)
    ensures finding == ((root || charter) && !exact),
{
    (root || charter) && !exact
}

pub fn filemap_strict_source(lean_path: bool, truth: bool, content: bool, lean_consumer: bool, lean_verifier: bool, committed: bool) -> (accepted: bool)
    ensures
        accepted == (lean_path && truth && content && lean_consumer && lean_verifier && committed),
        accepted ==> lean_path && lean_verifier,
{
    lean_path && truth && content && lean_consumer && lean_verifier && committed
}
}
