#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[path = "address_policy.rs"]
pub mod address;
#[path = "anchor_policy.rs"]
pub mod anchor;
#[path = "blueprint_policy.rs"]
pub mod blueprint;
#[path = "bootstrap_policy.rs"]
pub mod bootstrap;
#[path = "canonical_headers_policy.rs"]
pub mod canonical_headers;
#[path = "constructor_budget_policy.rs"]
pub mod constructor_budget;
#[path = "dispatch_policy.rs"]
pub mod dispatch;
#[path = "duplicate_policy.rs"]
pub mod duplicate;
#[path = "finding_policy.rs"]
pub mod finding;
#[path = "formula_policy.rs"]
pub(crate) mod formula;
#[path = "frozen_policy.rs"]
pub mod frozen;
#[path = "generality_policy.rs"]
pub mod generality;
#[path = "header_policy.rs"]
pub mod header;
#[path = "hearts_delta_policy.rs"]
pub mod hearts_delta;
#[path = "judge_inputs_policy.rs"]
pub mod judge_inputs;
#[path = "lean_closure_policy.rs"]
pub mod lean_closure;
#[path = "lean_consumers_policy.rs"]
pub mod lean_consumers;
#[path = "lean_plan_policy.rs"]
pub mod lean_plan;
#[path = "lean_report_policy.rs"]
pub mod lean_report;
#[path = "ledger_policy.rs"]
pub mod ledger;
#[path = "ledger_scan_policy.rs"]
pub mod ledger_scan;
#[path = "literature_policy.rs"]
pub mod literature;
#[path = "mirror_policy.rs"]
pub mod mirror;
#[path = "module_state_policy.rs"]
pub mod module_state;
#[path = "package_policy.rs"]
pub mod package;
#[path = "reg_policy.rs"]
pub mod reg;
#[path = "registration_policy.rs"]
pub mod registration;
#[path = "semantic_policy.rs"]
pub mod semantic;
#[path = "snapshot_policy.rs"]
pub mod snapshot;
#[path = "source_catalog_policy.rs"]
pub mod source_catalog;
#[path = "source_entry/manifest/decisions.rs"]
pub mod source_manifest;
#[path = "stage_policy.rs"]
pub mod stage;
#[path = "stage_json_policy.rs"]
pub mod stage_json;
#[path = "status_policy.rs"]
pub mod status;
#[path = "target_policy.rs"]
pub mod target;
#[path = "template_binding_policy.rs"]
pub mod template_binding;
#[path = "topology_policy.rs"]
pub mod topology;
#[path = "utility_admission_policy.rs"]
pub(crate) mod utility_admission;
#[path = "utility_classification_policy.rs"]
pub(crate) mod utility_classification;
#[path = "utility_selection_policy.rs"]
pub(crate) mod utility_selection;

verus! {

// 0 is within limits, 1 observes an artifact, 2 blocks an artifact or directory.
pub fn current_capacity(count: u32, soft: u32, hard: u32, directory: bool, tolerance: u32)
    -> (level: u8)
    ensures level <= 2,
        directory ==> ((level == 2) == (count > tolerance) && level != 1),
        !directory ==> ((level == 2) == (count > hard)
            && (level == 1) == (soft < count <= hard)),
{
    if directory {
        if count > tolerance { 2 } else { 0 }
    } else if count > hard { 2 }
    else if count > soft { 1 }
    else { 0 }
}

pub fn library_document_blocks(added: bool, modified: bool, library: bool, markdown: bool,
    lines: Option<u32>, limit: u32) -> (block: bool)
    ensures block == ((added || modified) && library && markdown
        && match lines { Some(count) => count > limit, None => false }),
{
    if (!added && !modified) || !library || !markdown { return false; }
    match lines { Some(count) => count > limit, None => false }
}

// One bit per counted candidate path records membership in the protected snapshot.
pub fn delta_directory(touched: bool, present: &[bool], limit: usize) -> (level: u8)
    ensures level <= 2,
        (level == 0) == (!touched || present.len() <= limit),
        (level == 1) == (touched && present.len() > limit
            && (forall|i: int| 0 <= i < present.len() ==> #[trigger] present@[i])),
        (level == 2) == (touched && present.len() > limit
            && (exists|i: int| 0 <= i < present.len() && !#[trigger] present@[i])),
{
    if !touched || present.len() <= limit { return 0; }
    match first_missing_input(present) { Some(_) => 2, None => 1 }
}

pub fn structural_exclusion(docs: bool, manifest: bool, backfill: bool, digestion: bool,
    frozen: bool, blueprint: bool, markdown: bool) -> (excluded: bool)
    ensures excluded == (docs || manifest || backfill || digestion || frozen || (blueprint && markdown)),
{
    docs || manifest || backfill || digestion || frozen || (blueprint && markdown)
}

// Structural exclusions apply to both budgets. Dossiers only waive occupancy.
pub fn capacity_exclusions(structural: bool, dossier: bool, library: bool,
    claude: bool, data: bool) -> (flags: u32)
    ensures flags <= 3,
        (flags == 1 || flags == 3) == (structural || dossier),
        (flags >= 2) == (structural || library || claude || data),
{
    let lines = structural || library || claude || data;
    if structural || dossier {
        if lines { 3 } else { 1 }
    } else if lines { 2 } else { 0 }
}

pub open spec fn lf_count(text: Seq<u16>, n: nat) -> nat
    decreases n
{
    if n == 0 { 0 }
    else { lf_count(text, (n - 1) as nat) + (if text[n - 1] == 10 { 1nat } else { 0nat }) }
}

pub fn artifact_lines(text: &[u16]) -> (count: usize)
    requires text.len() < usize::MAX,
    ensures count == lf_count(text@, text.len() as nat)
        + (if text.len() > 0 && text@[text.len() - 1] == 10 { 0int } else { 1int }),
        count <= text.len() + 1,
{
    let mut i = 0;
    let mut lines = 0usize;
    while i < text.len()
        invariant lines <= i <= text.len(), text.len() < usize::MAX,
            lines == lf_count(text@, i as nat),
        decreases text.len() - i,
    {
        if text[i] == 10 { lines += 1; }
        proof { reveal_with_fuel(lf_count, 2); }
        i += 1;
    }
    if i > 0 && text[i - 1] == 10 { lines } else { lines + 1 }
}

pub fn count_member(excluded: bool, audit: bool, duplicate: bool) -> (include: bool)
    ensures include == (!excluded && (audit || !duplicate)),
{
    !excluded && (audit || !duplicate)
}

// Each row names the original material/change and the optional body to read.
// Only current applies line exclusions. Delta retains even deletions and misses.
pub open spec fn capacity_prefix(delta: bool, inputs: Seq<(u32, Option<usize>)>, n: nat)
    -> Seq<(usize, Option<usize>)>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prior = capacity_prefix(delta, inputs, (n - 1) as nat);
        let i = (n - 1) as usize;
        if delta { prior.push((i, inputs[n - 1].1)) }
        else if inputs[n - 1].0 < 2 { prior.push((i, Some(i))) }
        else { prior }
    }
}

pub fn capacity_inputs(delta: bool, inputs: &[(u32, Option<usize>)])
    -> (rows: Vec<(usize, Option<usize>)>)
    ensures rows@ == capacity_prefix(delta, inputs@, inputs.len() as nat),
        rows.len() <= inputs.len(),
        delta ==> rows.len() == inputs.len(),
        forall|j: int| 0 <= j < rows.len() ==> (#[trigger] rows@[j]).0 < inputs.len(),
        forall|j: int| 1 <= j < rows.len() ==> rows@[j - 1].0 < (#[trigger] rows@[j]).0,
{
    let mut rows: Vec<(usize, Option<usize>)> = Vec::new();
    let mut i = 0usize;
    while i < inputs.len()
        invariant
            i <= inputs.len(), rows.len() <= i,
            delta ==> rows.len() == i,
            rows@ == capacity_prefix(delta, inputs@, i as nat),
            forall|j: int| 0 <= j < rows.len() ==> (#[trigger] rows@[j]).0 < i,
            forall|j: int| 1 <= j < rows.len() ==> rows@[j - 1].0 < (#[trigger] rows@[j]).0,
        decreases inputs.len() - i,
    {
        if delta {
            rows.push((i, inputs[i].1));
        } else if inputs[i].0 < 2 {
            rows.push((i, Some(i)));
        }
        proof { reveal_with_fuel(capacity_prefix, 2); }
        i += 1;
    }
    rows
}

// Accumulate two independent existential facts over the changed paths.
// 1 means an implementation changed, 2 means capacity is affected.
pub fn source_impact(previous: u32, registered: bool, project: bool, rules: bool,
    csharp: bool, special: bool, excluded: bool) -> (mask: u32)
    requires previous <= 3,
    ensures
        mask <= 3,
        (mask == 1 || mask == 3) == (previous == 1 || previous == 3
            || registered || project || (rules && csharp) || special),
        (mask >= 2) == (previous >= 2 || !excluded),
{
    let implementation = previous == 1 || previous == 3 || registered || project
        || (rules && csharp) || special;
    if previous >= 2 || !excluded {
        if implementation { 3 } else { 2 }
    } else if implementation { 1 } else { 0 }
}

// Stages after the unconditional current SL-003 pass. 1 is delta SL-003, 2 is SL-015.
pub fn source_stages(protected: bool, recheck: bool, changed: bool, affected: bool)
    -> (plan: Vec<u8>)
    ensures
        (protected && ((recheck && changed) || affected))
            ==> (plan.len() == 2 && plan[0] == 1 && plan[1] == 2),
        !(protected && ((recheck && changed) || affected))
            ==> (plan.len() == 1 && plan[0] == 2),
{
    let mut plan = Vec::new();
    if protected && (affected || (recheck && changed)) { plan.push(1); }
    plan.push(2);
    plan
}

pub fn capacity_audit_blocks(count: u32, hard: u32, directory: bool, tolerance: u32)
    -> (blocks: bool)
    ensures blocks == (if directory { count > tolerance } else { count > hard }),
{
    current_capacity(count, hard, hard, directory, tolerance) == 2
}

// Reject an oversized entry before requesting the preceding batch.
// The target is a split point, not an individual blob limit.
pub fn audit_batch(used: usize, frame: usize, target: usize, maximum: usize)
    -> (split: Option<bool>)
    ensures
        split.is_none() == (frame > maximum),
        split.is_some() ==> split.unwrap() == (used != 0 && used as int + frame as int > target),
{
    if frame > maximum { None }
    else { Some(used != 0 && (used > target || frame > target - used)) }
}

pub fn gid_digits(digits: &[u8], count: usize) -> (valid: bool)
    ensures valid == (digits@.len() == count
        && forall|i: int| 0 <= i < digits@.len() ==> 48 <= #[trigger] digits@[i] <= 57),
{
    if digits.len() != count { return false; }
    let mut i = 0;
    while i < digits.len()
        invariant i <= digits.len(),
            forall|j: int| 0 <= j < i ==> 48 <= #[trigger] digits@[j] <= 57,
        decreases digits.len() - i,
    {
        if digits[i] < 48 || digits[i] > 57 { return false; }
        i += 1;
    }
    true
}

pub fn gid_formal_address(stratum: bool, special: bool, module: bool, buckets: &[bool], repeats: &[bool]) -> (valid: bool)
    ensures valid == (module && ((special && buckets@.len() == 0 && repeats@.len() == 0)
        || (stratum && buckets@.len() > 0 && repeats@.len() + 1 == buckets@.len()
            && (forall|i: int| 0 <= i < buckets@.len() ==> #[trigger] buckets@[i])
            && (forall|i: int| 0 <= i < repeats@.len() ==> !#[trigger] repeats@[i])))),
{
    if !module { return false; }
    if buckets.len() == 0 { return special && repeats.len() == 0; }
    if !stratum || repeats.len() != buckets.len() - 1 { return false; }
    let mut i = 0;
    while i < buckets.len()
        invariant i <= buckets.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] buckets@[j],
        decreases buckets.len() - i,
    {
        if !buckets[i] { return false; }
        i += 1;
    }
    let mut j = 0;
    while j < repeats.len()
        invariant j <= repeats.len(),
            forall|k: int| 0 <= k < j ==> !#[trigger] repeats@[k],
        decreases repeats.len() - j,
    {
        if repeats[j] { return false; }
        j += 1;
    }
    true
}

pub fn gid_tag(plane: u8, present: bool, kind: bool, frozen: bool) -> (valid: bool)
    ensures valid == (if plane == 69 { present && kind }
        else if plane == 80 { !present || frozen } else { !present }),
{
    if plane == 69 { present && kind }
    else if plane == 80 { !present || frozen }
    else { !present }
}

// SL-015. A component pin only delegates a complete Reg snapshot.
pub fn reg_verifier(component: bool, root: bool, manifest: bool, lakefile: bool) -> (run: bool)
    ensures run == (component && root && manifest && lakefile),
{
    component && root && manifest && lakefile
}

// A single tracked member keeps both inputs under the host's ownership.
pub fn inspector_untracked(manifest: bool, lakefile: bool) -> (absent: bool)
    ensures absent == (!manifest && !lakefile),
{
    !manifest && !lakefile
}

pub fn inspector_release(pin: bool, profile: bool) -> (read: bool)
    ensures read == (!pin && profile),
{
    !pin && profile
}

// The Reg verifier trusts exit zero. Inspector requires silent success
// and only recognizes a prefixed rejection on exit one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestReply { Pass, Rejected, Invalid }

pub fn manifest_reply(reg: bool, code: i32, silent: bool, tagged: bool) -> (reply: ManifestReply)
    ensures
        (reply is Pass) == (code == 0 && (reg || silent)),
        (reply is Rejected) == (tagged && code != 0 && (reg || code == 1)),
        (reply is Invalid) == (!(code == 0 && (reg || silent))
            && !(tagged && code != 0 && (reg || code == 1))),
{
    if code == 0 && (reg || silent) { ManifestReply::Pass }
    else if tagged && code != 0 && (reg || code == 1) { ManifestReply::Rejected }
    else { ManifestReply::Invalid }
}

pub fn inspector_enabled(reg: bool, omega: bool) -> (required: bool)
    ensures required == (reg || omega),
{
    reg || omega
}

pub fn inspector_revision(text: &[u8]) -> (valid: bool)
    ensures valid == (text.len() == 40 && forall|i:int| 0 <= i < text.len()
        ==> (48 <= #[trigger] text@[i] <= 57 || 97 <= text@[i] <= 102)),
{
    hex_identifier(text, 40, false)
}

pub fn inspector_inheritance(git: bool, inherited: bool) -> (valid: bool)
    ensures valid == (git ==> inherited),
{
    !git || inherited
}

pub fn inspector_omega(count: usize, dir: bool, git: bool, no_subdir: bool,
    oid: bool, tagged: bool) -> (valid: bool)
    ensures valid == (count == 1 && dir && git && no_subdir && oid && tagged),
{
    count == 1 && dir && git && no_subdir && oid && tagged
}

pub fn inspector_git_agrees(root_keys: usize, host_keys: usize, counts: &[bool]) -> (valid: bool)
    ensures valid == (root_keys == host_keys && root_keys == counts.len()
        && forall|i:int| 0 <= i < counts.len() ==> #[trigger] counts@[i]),
{
    root_keys == host_keys && root_keys == counts.len() && first_missing_input(counts).is_none()
}

pub fn inspector_paths(actual: usize, matches: &[usize]) -> (valid: bool)
    ensures valid == (actual == matches.len()
        && forall|i:int| 0 <= i < matches.len() ==> #[trigger] matches@[i] == 1),
{
    if actual != matches.len() { return false; }
    let mut i = 0;
    while i < matches.len()
        invariant
            i <= matches.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] matches@[j] == 1,
        decreases matches.len() - i,
    {
        if matches[i] != 1 { return false; }
        i += 1;
    }
    true
}

// Segment states are empty, ".", "..", a legal name and a rejected prefix.
pub open spec fn path_step(state: u8, unit: u16) -> u8 {
    if state == 4 || unit == 0 || unit == 92 { 4 }
    else if unit == 47 { if state == 3 { 0 } else { 4 } }
    else if unit == 46 && state < 2 { (state + 1) as u8 }
    else { 3 }
}

pub open spec fn path_prefix(path: Seq<u16>, n: nat) -> u8
    decreases n
{
    if n == 0 { 0 }
    else { path_step(path_prefix(path, (n - 1) as nat), path[n - 1]) }
}

pub fn repository_path(path: &[u16]) -> (accepted: bool)
    ensures accepted == (path_prefix(path@, path.len() as nat) == 3),
{
    let mut i = 0;
    let mut state = 0u8;
    while i < path.len()
        invariant
            i <= path.len(),
            state == path_prefix(path@, i as nat),
        decreases path.len() - i,
    {
        let unit = path[i];
        state = if state == 4 || unit == 0 || unit == 92 { 4 }
            else if unit == 47 { if state == 3 { 0 } else { 4 } }
            else if unit == 46 && state < 2 { state + 1 }
            else { 3 };
        proof { reveal_with_fuel(path_prefix, 2); }
        i += 1;
    }
    state == 3
}

pub fn input_path(path_ok: bool, trimmed: bool, printable_literal: bool, unique: bool) -> (accepted: bool)
    ensures accepted == (path_ok && trimmed && printable_literal && unique),
{
    path_ok && trimmed && printable_literal && unique
}

// Roles 1..5 are production, owned test, cross-cutting test, test support and compile-fail proof.
pub fn declaration_error(path_ok: bool, identity_ok: bool, role: u8, owned: u8, owner: u8,
    partition: u8, references_ok: bool) -> (error: u8)
    ensures
        error <= 6,
        (error == 0) == (path_ok && identity_ok && 1 <= role <= 5
            && owned == (if role == 1 { 1u8 } else { 0u8 })
            && owner == (if role == 2 { 1u8 } else { 0u8 })
            && partition == (if role == 2 || role == 3 { 1u8 } else { 0u8 })
            && references_ok),
        (!path_ok) == (error == 1),
        path_ok && (!identity_ok || role == 0 || role > 5) ==> error == 2,
{
    if !path_ok { 1 }
    else if !identity_ok || role == 0 || role > 5 { 2 }
    else if owned != (if role == 1 { 1 } else { 0 }) { 3 }
    else if owner != (if role == 2 { 1 } else { 0 }) { 4 }
    else if partition != (if role == 2 || role == 3 { 1 } else { 0 }) { 5 }
    else if !references_ok { 6 }
    else { 0 }
}

pub fn first_missing_input(present: &[bool]) -> (missing: Option<usize>)
    ensures
        match missing {
            Some(index) => index < present.len() && !present@[index as int]
                && forall|i: int| 0 <= i < index ==> #[trigger] present@[i],
            None => forall|i: int| 0 <= i < present.len() ==> #[trigger] present@[i],
        },
{
    let mut index = 0;
    while index < present.len()
        invariant
            index <= present.len(),
            forall|i: int| 0 <= i < index ==> #[trigger] present@[i],
        decreases present.len() - index,
    {
        if !present[index] {
            return Some(index);
        }
        index += 1;
    }
    None
}

// Caller side of the installed Inspector handoff. The pre-expansion Git
// paths and the current index are independent of the expanded change set.
pub fn inspector_candidate(enabled: bool, pin: bool, tool_change: bool,
                           has_inventory: bool, active: bool) -> (candidate: bool)
    ensures candidate == (enabled && pin && !tool_change && has_inventory && !active),
{
    enabled && pin && !tool_change && has_inventory && !active
}

pub fn inspector_registration(indexed: bool, regular: bool, read: bool,
                              retired: bool, plain: bool, changed: bool) -> (usable: bool)
    ensures usable == (indexed && regular && read && (!retired || (plain && !changed))),
{
    indexed && regular && read && (!retired || (plain && !changed))
}

pub fn inspector_supplement(body: bool, present: bool, indexed: bool, changed: bool) -> (valid: bool)
    ensures valid == (body && !present && !indexed && !changed),
{
    body && rule_material_lookup(present, indexed) && !changed
}

pub fn retired_inspector(registered: bool, complete: bool, no_overlay: bool, matched: bool) -> (keep: bool)
    ensures keep == (registered && complete && no_overlay && matched),
{
    registered && complete && no_overlay && matched
}

// A snapshot exposing the physical release pin uses the project registry.
pub fn use_rule_binding(pin: bool, binding_listed: bool) -> (bound: bool)
    ensures bound == (!pin && binding_listed),
{
    !pin && binding_listed
}

// The binding is parsed only after the legacy pin has disappeared from both views.
pub fn rule_retirement_binding(pin_read: bool, pin_listed: bool, binding_read: bool)
    -> (allowed: bool)
    ensures allowed == (!pin_read && !pin_listed && binding_read),
{
    !pin_read && !pin_listed && binding_read
}

pub fn rule_admission_profile(readable: bool, inventoried: bool) -> (available: bool)
    ensures available == (readable && inventoried),
{
    readable && inventoried
}

// A listed but unreadable path must never be replaced by packaged bytes.
pub fn rule_material_lookup(present: bool, inventoried: bool) -> (lookup: bool)
    ensures lookup == (!present && !inventoried),
{
    !present && !inventoried
}

pub fn rule_build_input_available(present: bool, inventoried: bool, released: bool) -> (available: bool)
    ensures available == (present || (!inventoried && released)),
{
    present || (rule_material_lookup(present, inventoried) && released)
}

pub fn use_published_project(observed: bool, tracked_on_other_side: bool) -> (use_digest: bool)
    ensures use_digest == (!observed && !tracked_on_other_side),
{
    !observed && !tracked_on_other_side
}

// The caller authenticates both inventories before looking up each archived
// project. Every selected lookup must succeed, with its original value and order.
pub fn historical_project_rows<T: Copy>(lookups: &[Option<T>]) -> (rows: Option<Vec<T>>)
    ensures
        match rows {
            Some(values) => values.len() == lookups.len()
                && forall|i: int| 0 <= i < lookups.len() ==> #[trigger] lookups@[i] == Some(values@[i]),
            None => exists|i: int| 0 <= i < lookups.len() && #[trigger] lookups@[i] == None::<T>,
        },
{
    let mut values = Vec::new();
    let mut index = 0;
    while index < lookups.len()
        invariant
            index <= lookups.len(),
            values.len() == index,
            forall|i: int| 0 <= i < index ==> #[trigger] lookups@[i] == Some(values@[i]),
        decreases lookups.len() - index,
    {
        match lookups[index] {
            Some(value) => values.push(value),
            None => return None,
        }
        index += 1;
    }
    Some(values)
}

// Each literal resolves to the snapshot (0), an analyzer (1), an issued check
// member (2), or a missing required input (3). The caller reads in that order.
pub fn material_source(local: bool, indexed: bool, analyzer: bool, issued: bool) -> (choice: u8)
    ensures choice <= 3,
        (choice == 0) == local,
        (choice == 1) == (!local && !indexed && analyzer),
        (choice == 2) == (!local && !indexed && !analyzer && issued),
        (choice == 3) == (!local && (indexed || (!analyzer && !issued))),
{
    if local { 0 }
    else if indexed { 3 }
    else if analyzer { 1 }
    else if issued { 2 }
    else { 3 }
}

// Presence is observed in a duplicate-free YAML mapping, in schema key order.
pub fn tower_keys(count: usize, present: &[bool]) -> (valid: bool)
    ensures valid == (count == present.len() && forall|i: int| 0 <= i < present.len() ==> present[i]),
{
    if count != present.len() { return false; }
    let mut i = 0usize;
    while i < present.len()
        invariant
            i <= present.len(),
            count == present.len(),
            forall|j: int| 0 <= j < i ==> present[j],
        decreases present.len() - i,
    {
        if !present[i] { return false; }
        i += 1;
    }
    true
}

pub fn use_published_tower(
    indexed: bool, observed: bool, authenticated_member: Option<bool>,
) -> (published: bool)
    ensures published == (!indexed && !observed && authenticated_member == Some(false)),
{
    !indexed && !observed && matches!(authenticated_member, Some(false))
}

pub fn use_historical_delta(
    change_count: usize, registration_removed: bool, pin_deleted: bool, candidate_has_release_paths: bool, registered: bool,
) -> (project: bool)
    ensures project == ((change_count == 1 || (change_count == 2 && registration_removed)) && pin_deleted && !candidate_has_release_paths && registered),
{
    (change_count == 1 || (change_count == 2 && registration_removed)) && pin_deleted && !candidate_has_release_paths && registered
}

// Both commands consume changed paths and optional scoped reports. Bit four
// represents a scope base for current admission or the required protected base for delta.
pub fn add_check_option(seen: u8, flag: u8, has_value: bool) -> (next: u8)
    ensures next == (if seen <= 7 && (flag == 1 || flag == 2 || flag == 4)
        && has_value && (seen & flag) == 0 { seen | flag } else { 8u8 }),
{
    if seen <= 7 && (flag == 1 || flag == 2 || flag == 4) && has_value && (seen & flag) == 0 {
        seen | flag
    } else {
        8
    }
}

pub fn report_bytes_equal(first: &[u8], next: &[u8]) -> (equal: bool)
    ensures equal == (first@ == next@),
{
    if first.len() != next.len() { return false; }
    let mut i = 0;
    while i < first.len()
        invariant
            i <= first.len(), first.len() == next.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] first@[j] == next@[j],
        decreases first.len() - i,
    {
        if first[i] != next[i] { return false; }
        i += 1;
    }
    assert(first@ =~= next@);
    true
}

// 0 valid, 1 missing terminator, 2 empty path. Check termination first.
pub fn path_manifest(text: &[u16]) -> (status: u32)
    ensures
        status <= 2,
        (status == 1) == (text.len() > 0 && text@[text.len() - 1] != 0),
        (status == 2) == (text.len() > 0 && text@[text.len() - 1] == 0 &&
            exists|j: int| 0 <= j < text.len() && #[trigger] text@[j] == 0
                && (j == 0 || text@[j - 1] == 0)),
{
    if text.is_empty() { return 0; }
    if text[text.len() - 1] != 0 { return 1; }
    let mut i = 0;
    while i < text.len()
        invariant
            text.len() > 0,
            text@[text.len() - 1] == 0,
            i <= text.len(),
            forall|j: int| 0 <= j < i && #[trigger] text@[j] == 0
                ==> j > 0 && text@[j - 1] != 0,
        decreases text.len() - i,
    {
        if text[i] == 0 && (i == 0 || text[i - 1] == 0) {
            assert(text@[i as int] == 0);
            return 2;
        }
        i += 1;
    }
    0
}

// The adapter maps every ordinal name to its first index. For root checks,
// requested names occupy the prefix and the rest come from one bundle.
pub fn scoped_artifacts_unique(first: &[usize]) -> (unique: bool)
    ensures unique == (forall|j: int| 0 <= j < first.len() ==> #[trigger] first@[j] == j),
{
    let mut i = 0;
    while i < first.len()
        invariant
            i <= first.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] first@[j] == j,
        decreases first.len() - i,
    {
        if first[i] != i { return false; }
        i += 1;
    }
    true
}

// PrecomputedLeanReportSource.VerificationBudget uses 384 KiB/s and
// TimeSpan ticks (100 ns). Clamp before multiplication so large files
// cannot overflow the intermediate result.
pub fn scoped_verification_ticks(bytes: u64) -> (ticks: u64)
    ensures
        3_000_000_000 <= ticks <= 6_000_000_000,
        bytes <= 117_964_800 ==> ticks == 3_000_000_000,
        bytes >= 235_929_600 ==> ticks == 6_000_000_000,
        117_964_800 <= bytes <= 235_929_600 ==> ticks == (bytes as int * 10_000_000) / 393_216,
{
    if bytes <= 117_964_800 { 3_000_000_000 }
    else if bytes >= 235_929_600 { 6_000_000_000 }
    else { bytes * 10_000_000 / 393_216 }
}

pub fn scoped_roots_allowed(first: &[usize], requested: usize) -> (allowed: bool)
    ensures allowed == (requested < first.len() &&
        forall|j: int| requested <= j < first.len() ==> #[trigger] first@[j] < requested),
{
    if requested >= first.len() { return false; }
    let mut i = requested;
    while i < first.len()
        invariant
            requested <= i <= first.len(),
            forall|j: int| requested <= j < i ==> #[trigger] first@[j] < requested,
        decreases first.len() - i,
    {
        if first[i] >= requested { return false; }
        i += 1;
    }
    true
}

// The accumulated table and each individual report are unique by RepoPath.
// A new row gets -1. A shared dependency refers to its first retained row.
pub fn scoped_module_rows(first: &[usize], previous: usize) -> (out: Option<Vec<i32>>)
    requires previous <= first.len() <= i32::MAX,
    ensures match out {
        Some(rows) => rows.len() == first.len() - previous
            && (forall|j: int| 0 <= j < previous ==> #[trigger] first@[j] == j)
            && (forall|j: int| 0 <= j < rows.len() ==>
                ((#[trigger] rows@[j] == -1 && first@[previous + j] == previous + j)
                || (0 <= rows@[j] < previous && rows@[j] == first@[previous + j]))),
        None => exists|i: int| 0 <= i < first.len() && #[trigger] first@[i] != i
            && (i < previous || first@[i] >= previous),
    },
{
    let mut rows: Vec<i32> = Vec::new();
    let mut i = 0usize;
    while i < first.len()
        invariant
            previous <= first.len() <= i32::MAX, i <= first.len(),
            rows.len() == (if i < previous { 0int } else { i - previous }),
            forall|j: int| 0 <= j < previous && j < i ==> #[trigger] first@[j] == j,
            forall|j: int| 0 <= j < rows.len() ==>
                ((#[trigger] rows@[j] == -1 && first@[previous + j] == previous + j)
                || (0 <= rows@[j] < previous && rows@[j] == first@[previous + j])),
        decreases first.len() - i,
    {
        if i < previous {
            if first[i] != i { return None; }
        } else if first[i] == i {
            rows.push(-1);
        } else if first[i] < previous {
            rows.push(first[i] as i32);
        } else {
            return None;
        }
        i += 1;
    }
    Some(rows)
}

// The outer cursor counts artifacts. A capture callback owns a nested
// cursor over that bundle, so returning from Capture also closes the bundle.
#[derive(Clone, Copy)]
pub enum ScopedStep {
    Project, Workspace, Capture, Agreement,
    Roots, Load, Verify, Observe, Origins, Digest, Retain, Repeat,
    Done, Failed,
}

pub fn scoped_start(bundle: bool, artifacts: usize, targets: usize, changes: bool)
    -> (step: ScopedStep)
    ensures
        (step is Roots) == bundle,
        (step is Project) == (!bundle && artifacts > 0 && changes),
        (step is Workspace) == (!bundle && artifacts > 0 && !changes),
        (step is Agreement) == (!bundle && artifacts == 0 && targets > 0),
        (step is Done) == (!bundle && artifacts == 0 && targets == 0),
{
    if bundle { ScopedStep::Roots }
    else if artifacts == 0 {
        if targets == 0 { ScopedStep::Done } else { ScopedStep::Agreement }
    }
    else if changes { ScopedStep::Project }
    else { ScopedStep::Workspace }
}

// Origins returns the authenticated row count. Digest returns the index
// computed by scoped_module_rows (-1 for a new row). Errors return -2.
pub fn scoped_advance(step: ScopedStep, index: usize, limit: usize, reply: i32)
    -> (next: (ScopedStep, usize))
    requires index < usize::MAX,
    ensures
        next.1 < usize::MAX,
        reply < -1 ==> next.0 is Failed,
        reply == -1 && !(step is Digest) ==> next.0 is Failed,
        reply > 0 && !(step is Origins || step is Digest) ==> next.0 is Failed,
        (next.0 is Agreement) == (step is Capture && reply == 0 && index + 1 >= limit),
        (next.0 is Done) == (reply == 0 && (step is Agreement || step is Origins ||
            ((step is Retain || step is Repeat) && index + 1 >= limit))),
        reply == 0 && step is Project ==> next.0 is Workspace && next.1 == 0,
        reply == 0 && step is Workspace ==> next.0 is Capture && next.1 == index,
        reply == 0 && step is Capture ==> (
            if index + 1 < limit { next.0 is Workspace && next.1 == index + 1 }
            else { next.0 is Agreement && next.1 == 0 }),
        reply == 0 && step is Roots ==> next.0 is Load,
        reply == 0 && step is Load ==> next.0 is Verify,
        reply == 0 && step is Verify ==> next.0 is Observe,
        reply == 0 && step is Observe ==> next.0 is Origins,
        reply > 0 && step is Origins ==> next.0 is Digest && next.1 == 0,
        reply == -1 && step is Digest ==> next.0 is Retain && next.1 == index,
        reply >= 0 && step is Digest ==> next.0 is Repeat && next.1 == index,
        reply == 0 && (step is Retain || step is Repeat) ==> (
            if index + 1 < limit { next.0 is Digest && next.1 == index + 1 }
            else { next.0 is Done }),
{
    use self::ScopedStep::*;
    if reply < -1 || (reply == -1 && !matches!(step, Digest))
        || (reply > 0 && !matches!(step, Origins | Digest)) {
        return (Failed, 0);
    }
    match step {
        Project => (Workspace, 0),
        Workspace => (Capture, index),
        Capture => if index + 1 < limit { (Workspace, index + 1) } else { (Agreement, 0) },
        Agreement => (Done, 0),
        Roots => (Load, 0),
        Load => (Verify, 0),
        Verify => (Observe, 0),
        Observe => (Origins, 0),
        Origins => if reply == 0 { (Done, 0) } else { (Digest, 0) },
        Digest => if reply == -1 { (Retain, index) } else { (Repeat, index) },
        Retain | Repeat => if index + 1 < limit { (Digest, index + 1) } else { (Done, 0) },
        Done | Failed => (Failed, 0),
    }
}

// The adapter sorts and deduplicates the requested and observed root names.
pub fn report_roots_equal(requested: &[Vec<u8>], seen: &[Vec<u8>]) -> (equal: bool)
    ensures equal == (requested.len() == seen.len() &&
        forall|j: int| 0 <= j < requested.len() ==> (#[trigger] requested@[j])@ == seen@[j]@),
{
    if requested.len() != seen.len() { return false; }
    let mut i = 0;
    while i < requested.len()
        invariant
            i <= requested.len(), requested.len() == seen.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] requested@[j])@ == seen@[j]@,
        decreases requested.len() - i,
    {
        if !report_bytes_equal(&requested[i], &seen[i]) { return false; }
        i += 1;
    }
    true
}

pub fn report_workspace_allowed(absolute: bool, regular: bool, mode: u32) -> (allowed: bool)
    ensures allowed == (absolute && regular && (mode & 0o111u32) != 0),
{
    absolute && regular && (mode & 0o111u32) != 0
}

pub fn check_options_complete(seen: u8, delta: bool) -> (accepted: bool)
    ensures accepted == (seen <= 7 && (seen & 1) != 0 && (!delta || (seen & 4) != 0)),
{
    seen <= 7 && (seen & 1) != 0 && (!delta || (seen & 4) != 0)
}

pub fn source_options_complete(count: usize, current: bool, protected: bool) -> (accepted: bool)
    ensures accepted == (current && (count == 1 || (count == 3 && protected))),
{
    current && (count == 1 || (count == 3 && protected))
}

pub fn gate_authority_options_complete(count: usize, check: bool) -> (accepted: bool)
    ensures accepted == (count == 1 && check),
{
    count == 1 && check
}


pub fn gate_catalog_ordered(count: usize, ordered: &[bool]) -> (valid: bool)
    ensures valid == (count > 0 && ordered@.len() + 1 == count
        && forall|i:int| 0 <= i < ordered@.len() ==> #[trigger] ordered@[i]),
{
    count > 0 && ordered.len() == count - 1 && first_missing_input(ordered).is_none()
}

// Decode stderr only for a nonzero exit. The runtime supplies strict UTF-8
// decoding and trimming. Only successfully decoded blank text uses fallback.
pub(crate) fn git_stderr_required(code: i32) -> (required: bool)
    ensures required == (code != 0),
{ code != 0 }

pub(crate) fn git_failure_text<'a>(decoded: Result<&'a str, String>, fallback: &'a str)
    -> (detail: Result<&'a str, String>)
    ensures
        match decoded {
            Err(message) => detail == Result::<&str, String>::Err(message),
            Ok(text) => detail == Result::<&str, String>::Ok(
                if text@.len() == 0 { fallback } else { text }
            ),
        },
{
    match decoded {
        Ok(text) => Ok(if text.is_empty() { fallback } else { text }),
        Err(message) => Err(message),
    }
}

pub fn git_entry_mode(regular: bool, executable: bool, link: bool, blob: bool, sized: bool)
    -> (accepted: bool)
    ensures accepted == ((regular || executable || link) && blob && sized),
{
    (regular || executable || link) && blob && sized
}

pub fn git_keep_body(requested: bool, pin: bool, link: bool, document: bool) -> (keep: bool)
    ensures keep == (requested || pin || link || document),
{
    requested || pin || link || document
}

pub fn git_fetch_object(keep: bool, hashing: bool, previous: bool, duplicate: bool) -> (read: bool)
    ensures read == ((keep || hashing) && !previous && !duplicate),
{
    (keep || hashing) && !previous && !duplicate
}

pub fn git_scope_referent(seen: bool, exact: bool, child: bool) -> (add: bool)
    ensures add == (!seen && (exact || child)),
{
    !seen && (exact || child)
}

pub fn git_batch_limit(used: i32, size: i64, oid_units: i32) -> (limit: i32)
    ensures
        (limit >= 0) == (used >= 0 && size >= 0 && oid_units >= 0 &&
            used as int + size as int + oid_units as int + 64 <= 2147483647),
        limit >= 0 ==> limit as int == used as int + size as int + oid_units as int + 64,
{
    if used < 0 || size < 0 || oid_units < 0 || size > 2147483647 { return -1; }
    let total = used as i64 + size + oid_units as i64 + 64;
    if total > 2147483647 { -1 } else { total as i32 }
}

pub fn git_batch_header(oid_matches: bool, blob: bool, exact_fields: bool, size: i64,
    expected: i64, streamed: bool, bytes: usize) -> (ok: bool)
    ensures ok == (oid_matches && blob && exact_fields && size >= 0 && size == expected
                     && (!streamed || bytes <= 256)),
{
    oid_matches && blob && exact_fields && size >= 0 && size == expected && (!streamed || bytes <= 256)
}

pub fn git_batch_end(start: usize, size: usize, len: usize) -> (end: Option<usize>)
    ensures
        end.is_some() == ((start as int + size as int) < len),
        end.is_some() ==> end.unwrap() as int == start as int + size as int && end.unwrap() < len,
{
    if start >= len || size >= len - start { None } else { Some(start + size) }
}

pub fn git_batch_boundary(terminal: bool, complete: bool, next: i32) -> (ok: bool)
    ensures ok == (if terminal { next == -1 } else { complete && next == 10 }),
{
    if terminal { next == -1 } else { complete && next == 10 }
}

pub fn git_scope_break(magic: bool, nonempty: bool, used: usize, extra: usize, limit: usize)
    -> (split: bool)
    ensures split == (!magic && nonempty && used as int + extra as int > limit),
{
    !magic && nonempty && (used > limit || extra > limit - used)
}

pub fn git_expand_shallow(magic: bool, simple: bool, valid: bool, plain: bool)
    -> (expand: bool)
    ensures expand == (!magic && simple && valid && plain),
{
    !magic && simple && valid && plain
}

pub fn git_inventory_conflict(indexed: bool, pinned: bool, mode_changed: bool)
    -> (conflict: bool)
    ensures conflict == (indexed && (pinned || mode_changed)),
{
    indexed && (pinned || mode_changed)
}

pub fn release_hex(text: &[u8], digest: bool) -> (valid: bool)
    ensures valid == (text.len() == (if digest { 64usize } else { 40usize })
        && forall|i:int| 0 <= i < text.len() ==> (48 <= #[trigger] text@[i] <= 57
            || 97 <= text@[i] <= 102 || (!digest && 65 <= text@[i] <= 70))),
{
    hex_identifier(text, if digest { 64 } else { 40 }, !digest)
}

fn hex_fold(byte: u8) -> (value: u8)
    ensures value == (if 65 <= byte <= 70 { byte + 32 } else { byte as int }),
{
    if 65 <= byte && byte <= 70 { byte + 32 } else { byte }
}

pub fn protected_commit(base: &[u8], resolved: &[u8]) -> (same: bool)
    ensures same == (base.len() == 40 && resolved.len() == 40 &&
        forall|i:int| 0 <= i < 40 ==>
            (if 65 <= #[trigger] base@[i] <= 70 { base@[i] + 32 } else { base@[i] as int })
            == (if 65 <= #[trigger] resolved@[i] <= 70 { resolved@[i] + 32 } else { resolved@[i] as int })),
{
    if base.len() != 40 || resolved.len() != 40 { return false; }
    let mut i = 0;
    while i < 40
        invariant
            i <= 40, base.len() == 40, resolved.len() == 40,
            forall|j:int| 0 <= j < i ==>
                (if 65 <= #[trigger] base@[j] <= 70 { base@[j] + 32 } else { base@[j] as int })
                == (if 65 <= #[trigger] resolved@[j] <= 70 { resolved@[j] + 32 } else { resolved@[j] as int }),
        decreases 40 - i,
    {
        if hex_fold(base[i]) != hex_fold(resolved[i]) { return false; }
        i += 1;
    }
    true
}

// Probe results select immutable tree comparison, working tree diff or failure.
pub fn comparison_probe(exit: i32) -> (action: u8)
    ensures action == (if exit == 0 { 0u8 } else if exit == 1 { 1u8 } else { 2u8 }),
{
    if exit == 0 { 0 } else if exit == 1 { 1 } else { 2 }
}

fn hex_identifier(text: &[u8], length: usize, uppercase: bool) -> (valid: bool)
    ensures valid == (text.len() == length
        && forall|i:int| 0 <= i < text.len() ==> (48 <= #[trigger] text@[i] <= 57
            || 97 <= text@[i] <= 102 || (uppercase && 65 <= text@[i] <= 70))),
{
    if text.len() != length { return false; }
    let mut i = 0;
    while i < text.len()
        invariant i <= text.len(),
            forall|j:int| 0 <= j < i ==> (48 <= #[trigger] text@[j] <= 57
                || 97 <= text@[j] <= 102 || (uppercase && 65 <= text@[j] <= 70)),
        decreases text.len() - i,
    {
        let c = text[i];
        if !(48 <= c && c <= 57 || 97 <= c && c <= 102
            || (uppercase && 65 <= c && c <= 70)) { return false; }
        i += 1;
    }
    true
}

pub fn release_member(regular: bool, tool: bool, path: bool, executable: bool) -> (mode: u8)
    ensures mode == (if !regular || !tool || !path { 0u8 } else if executable { 2u8 } else { 1u8 }),
{
    if !regular || !tool || !path { 0 } else if executable { 2 } else { 1 }
}

pub fn release_matches(regular: bool, mode: bool, bytes: Option<bool>, hash: Option<bool>) -> (valid: bool)
    ensures valid == (regular && mode && bytes != Some(false) && hash != Some(false)),
{
    regular && mode && bytes != Some(false) && hash != Some(false)
}

// RawChangeKind: Added, Modified, Deleted, Copied. None means no change.
pub fn release_change(before: bool, after: bool, same_mode: bool, same_body: bool) -> (kind: Option<u8>)
    ensures kind == (if !before && after { Some(0u8) } else if before && !after { Some(2u8) }
        else if before && after && (!same_mode || !same_body) { Some(1u8) } else { None }),
{
    if before != after {
        if after { Some(0) } else { Some(2) }
    } else if before && !(same_mode && same_body) { Some(1) } else { None }
}

// The source of a pure copy contributes provenance, not a changed path.
// If the source also changed, git_preferred_change retains that change.
pub fn manifest_change(kind: u8) -> (included: bool)
    ensures
        included == (kind != 3),
        kind <= 3 ==> (included == (kind == 0 || kind == 1 || kind == 2)),
{
    kind != 3
}

// Both the owner and the changed file must still exist. A copy source
// can affect rule implementation without requiring new Lean evidence.
pub fn delta_evidence(kind: u8, member: bool, owner: bool, input: bool, reported: bool)
    -> (valid: bool)
    ensures !valid == (kind != 3 && member && owner && input && !reported),
{
    !manifest_change(kind) || !member || !owner || !input || reported
}

pub fn base_fact_affected(implementation: bool, raw: bool) -> (affected: bool)
    ensures affected == (implementation || raw),
{
    implementation || raw
}

pub fn git_preferred_change(first: u8, second: u8) -> (kind: u8)
    requires first <= 3, second <= 3,
    ensures kind == (if first == 2 || second == 2 { 2u8 } else if first == 0 || second == 0 { 0u8 }
        else if first == 1 || second == 1 { 1u8 } else { 3u8 }),
{
    if first == 2 || second == 2 { 2 } else if first < second { first } else { second }
}

pub fn git_untracked(previous: Option<u8>) -> (result: (u8, bool))
    ensures result.0 == (match previous { Some(kind) => kind, None => 0u8 }),
        result.1 == (previous == Some(2u8)),
{
    match previous { Some(kind) => (kind, kind == 2), None => (0, false) }
}

// A missing tool body disables projection only when the package actually
// needs to read it. Implementation imports belong to the ordinary rule.
pub fn historical_body(tool: bool, read: bool) -> (available: bool)
    ensures available == (!tool || read),
{
    !tool || read
}

pub fn historical_edge(implementation: bool, inspector: bool, resolved: bool, required: bool) -> (action: u8)
    ensures
        action == 1 <==> !implementation && !inspector && resolved,
        action == 2 <==> !implementation && !inspector && !resolved && required,
        action <= 2,
{
    if implementation || inspector { 0 }
    else if resolved { 1 }
    else if required { 2 }
    else { 0 }
}

pub fn delta_declaration(change_count: usize, map_kind: Option<u8>) -> (selected: bool)
    ensures selected == (change_count == 2 && map_kind == Some(1u8)),
{
    change_count == 2 && matches!(map_kind, Some(1))
}

pub fn delta_selector_unavailable(removed: bool, code: i32, empty: bool, unknown: bool) -> (fallback: bool)
    ensures fallback == (removed && code == 1 && empty && unknown),
{
    removed && code == 1 && empty && unknown
}

pub fn retired_eligible(available: bool, pin_absent: bool, active: bool, registration_ok: bool)
    -> (eligible: bool)
    ensures eligible == (available && pin_absent && !active && registration_ok),
{
    available && pin_absent && !active && registration_ok
}

// A silent exit 1 means the installed selector has no inventory for this
// revision. A successful invocation still has to pass path validation.
pub enum InventoryReply { Parse, Unavailable, Failed }

pub fn inventory_reply(exit: i32, stdout_empty: bool, stderr_empty: bool) -> (reply: InventoryReply)
    ensures
        (reply is Parse) == (exit == 0 && stderr_empty),
        (reply is Unavailable) == (exit == 1 && stdout_empty && stderr_empty),
        (reply is Failed) == (!stderr_empty || (exit != 0 && (exit != 1 || !stdout_empty))),
{
    if !stderr_empty { InventoryReply::Failed }
    else if exit == 0 { InventoryReply::Parse }
    else if exit == 1 && stdout_empty { InventoryReply::Unavailable }
    else { InventoryReply::Failed }
}

pub fn release_source(pin: bool, tools: bool) -> (source: u8)
    ensures source == (if !pin { 0u8 } else if tools { 2u8 } else { 1u8 }),
{
    if !pin { 0 } else if tools { 2 } else { 1 }
}

pub fn git_record_end(bytes: &[u8]) -> (end: Option<usize>)
    ensures match end {
        Some(i) => i < bytes.len() && bytes@[i as int] == 0
            && (forall|j:int| 0 <= j < i ==> #[trigger] bytes@[j] != 0),
        None => forall|j:int| 0 <= j < bytes.len() ==> #[trigger] bytes@[j] != 0,
    },
{
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] bytes@[j] != 0,
        decreases bytes.len() - i,
    {
        if bytes[i] == 0 { return Some(i); }
        i += 1;
    }
    None
}

pub fn git_fields(tree: bool, count: usize, stage_zero: bool, valid_path: bool) -> (valid: bool)
    ensures valid == (if tree { (count == 3 || count == 4) && valid_path }
                      else { count == 3 && stage_zero }),
{
    if tree { (count == 3 || count == 4) && valid_path }
    else { count == 3 && stage_zero }
}

pub fn manifest_order(indices: &[usize], size: usize) -> (valid: bool)
    ensures valid == (forall|i:int| 0 <= i < indices@.len() ==>
        (#[trigger] indices@[i] < size && (i == 0 || indices@[i-1] < indices@[i]))),
{
    let mut i = 0;
    while i < indices.len()
        invariant i <= indices.len(),
            forall|j:int| 0 <= j < i ==> (#[trigger] indices@[j] < size
                && (j == 0 || indices@[j-1] < indices@[j])),
        decreases indices.len() - i,
    {
        if indices[i] >= size || (i != 0 && indices[i-1] >= indices[i]) { return false; }
        i += 1;
    }
    true
}

pub fn plane_use_protected(current: bool, protected: bool) -> (deleted: bool)
    ensures deleted == (!current && protected),
{
    !current && protected
}

// The first two bits record the planes already seen. A terminal failure is
// returned before any later endpoint can change the diagnostic.
pub fn plane_step(state: u32, matches: usize, policy_path: bool, judge: bool) -> (next: u32)
    requires state <= 3,
    ensures
        next <= 5,
        (next == 4) == (matches != 1),
        (next == 5) == (matches == 1 && policy_path && !judge),
        next < 4 ==> ((next == 1 || next == 3) == (judge || state == 1 || state == 3)),
        next < 4 ==> ((next == 2 || next == 3) == (!judge || state == 2 || state == 3)),
{
    if matches != 1 { 4 }
    else if policy_path && !judge { 5 }
    else if judge { if state == 2 || state == 3 { 3 } else { 1 } }
    else if state == 1 || state == 3 { 3 }
    else { 2 }
}

// Commit a successful delivery only when the queue still has that exact record.
pub fn review_queue_prefix(code: i32, current: &[u8], delivered: &[u8]) -> (advance: bool)
    ensures advance == (code == 0 && delivered.len() > 0 && current@ == delivered@),
{
    if code != 0 || delivered.len() == 0 || current.len() != delivered.len() {
        return false;
    }
    let mut pos = 0;
    while pos < current.len()
        invariant
            pos <= current.len(), current.len() == delivered.len(),
            forall|i: int| 0 <= i < pos ==> #[trigger] current@[i] == delivered@[i],
        decreases current.len() - pos,
    {
        if current[pos] != delivered[pos] { return false; }
        pos += 1;
    }
    assert(current@ =~= delivered@);
    true
}

pub enum MirrorVerdict { Red, Green, Incomplete }

pub fn mirror_verdict(red: bool, exact_names: bool, all_pass: bool) -> (verdict: MirrorVerdict)
    ensures
        (verdict is Red) == red,
        (verdict is Green) == (!red && exact_names && all_pass),
        (verdict is Incomplete) == (!red && (!exact_names || !all_pass)),
{
    if red { MirrorVerdict::Red }
    else if exact_names && all_pass { MirrorVerdict::Green }
    else { MirrorVerdict::Incomplete }
}

pub enum SeatCapacity { Busy, Full, Available }

pub fn seat_capacity(busy: bool, running: usize, cap: u64) -> (decision: SeatCapacity)
    ensures
        (decision is Busy) == busy,
        (decision is Full) == (!busy && (running as int) >= (cap as int)),
        (decision is Available) == (!busy && (running as int) < (cap as int)),
{
    if busy { SeatCapacity::Busy }
    else if running as u64 >= cap { SeatCapacity::Full }
    else { SeatCapacity::Available }
}

pub fn aged_seat(priority: u8, waited_seconds: u64, low_running: usize) -> (bypass: bool)
    ensures bypass == (priority == 2 && waited_seconds >= 14400 && low_running < 2)
{
    priority == 2 && waited_seconds >= 14400 && low_running < 2
}

pub fn waiter_precedes(same_name: bool, own: u8, other: u8, running: bool, busy: bool) -> (wait: bool)
    ensures wait == (!same_name && other < own && !running && !busy)
{
    !same_name && other < own && !running && !busy
}

pub enum FilingAction { Keep, Changed, Create }

pub fn filing_action(mapped: bool, snapshot_matches: bool) -> (action: FilingAction)
    ensures
        (action is Keep) == mapped,
        (action is Changed) == (!mapped && !snapshot_matches),
        (action is Create) == (!mapped && snapshot_matches),
{
    if mapped { FilingAction::Keep }
    else if snapshot_matches { FilingAction::Create }
    else { FilingAction::Changed }
}

pub enum SearchRetry { Stop, EmptyEof, Quota(u8) }

// The EOF retry belongs only to the first attempt. Quota waits can follow it.
pub fn search_retry(code: i32, first: bool, empty_eof: bool, quota: bool, used: u8) -> (next: SearchRetry)
    ensures
        (next is EmptyEof) == (code == 1 && first && empty_eof),
        (next is Quota) == (code == 1 && !(first && empty_eof) && quota && used < 6),
        match next { SearchRetry::Quota(n) => n as int == used as int + 1 && 1 <= n <= 6, _ => true },
{
    if code != 1 { SearchRetry::Stop }
    else if first && empty_eof { SearchRetry::EmptyEof }
    else if quota && used < 6 { SearchRetry::Quota(used + 1) }
    else { SearchRetry::Stop }
}

// Return the first unclaimed attempt at or after start, or the end of the supplied range.
pub fn first_free_attempt(occupied: &[bool], start: usize) -> (selected: usize)
    ensures
        selected <= occupied.len(),
        selected < occupied.len() ==> start <= selected && !occupied@[selected as int],
        forall|i: int| start <= i < selected ==> #[trigger] occupied@[i],
{
    if start >= occupied.len() {
        return occupied.len();
    }
    let mut attempt = start;
    while attempt < occupied.len()
        invariant
            start <= attempt <= occupied.len(),
            forall|i: int| start <= i < attempt ==> #[trigger] occupied@[i],
        decreases occupied.len() - attempt,
    {
        if !occupied[attempt] {
            return attempt;
        }
        attempt += 1;
    }
    attempt
}

// Digits arrive most-significant first with leading zeroes removed. Ties use the original path.
pub fn prefer_attempt_result(candidate: &[u8], current: &[u8], later_path: bool) -> (prefer: bool)
    ensures
        candidate.len() != current.len() ==> prefer == (candidate.len() > current.len()),
        candidate@ == current@ ==> prefer == later_path,
        forall|i: int| candidate.len() == current.len() && 0 <= i < candidate.len()
            && (forall|j: int| 0 <= j < i ==> #[trigger] candidate@[j] == current@[j])
            && #[trigger] candidate@[i] != current@[i] ==> prefer == (candidate@[i] > current@[i]),
{
    if candidate.len() != current.len() {
        return candidate.len() > current.len();
    }
    let mut i = 0;
    while i < candidate.len()
        invariant
            candidate.len() == current.len(),
            i <= candidate.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] candidate@[j] == current@[j],
        decreases candidate.len() - i,
    {
        if candidate[i] != current[i] {
            return candidate[i] > current[i];
        }
        i += 1;
    }
    later_path
}

pub fn review_brief_ready(bytes: u64) -> (ready: bool)
    ensures ready == (bytes > 5000),
{
    bytes > 5000
}

/// Continue the lane beyond both the historical named seat and its issued runner ID.
pub fn next_lane_attempt(historical: u64, issued: u64) -> (attempt: Option<u64>)
    ensures
        attempt.is_none() == (historical == u64::MAX || issued == u64::MAX),
        attempt matches Some(n) ==> n > historical && n > issued
            && (n as int == historical as int + 1 || n as int == issued as int + 1),
{
    let last = if historical > issued { historical } else { issued };
    if last == u64::MAX { None } else { Some(last + 1) }
}

pub fn verdict_preview_length(characters: usize) -> (kept: usize)
    ensures
        characters <= 40 ==> kept == characters,
        characters > 40 ==> kept == 37,
        kept <= characters,
{
    if characters <= 40 { characters } else { 37 }
}

pub fn research_ci_green(required: bool, current: bool) -> (green: bool)
    ensures green == (required && current),
{
    required && current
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

/// Adding one counted file to each directory must fit both admission bounds.
pub fn formalization_fits(lean: usize, blueprint: usize, limit: usize) -> (fits: bool)
    ensures fits == (lean as int + 1 <= limit as int && blueprint as int + 1 <= limit as int),
{
    lean < limit && blueprint < limit
}

// Same production predicates as the independently released FILEMAP reader (#451).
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

// Wire result: accept, continue semantic checks, external, cardinality, exact, strict.
pub fn repository_entry(
    registration: Registration, requires_exact: bool, strict: bool, valid_source: bool,
    exact: bool, coordinate: bool,
) -> (decision: u32)
    ensures
        (decision == 2) == (registration is External),
        (decision == 3) == (!(registration is External) && !(registration is Unique)),
        (decision == 4) == (registration is Unique && requires_exact),
        (decision == 5) == (registration is Unique && !requires_exact && strict && !valid_source),
        (decision == 1) == (registration is Unique && !requires_exact && !strict && (!exact || coordinate)),
        (decision == 0) == (registration is Unique && !requires_exact
            && ((strict && valid_source) || (!strict && exact && !coordinate))),
        decision <= 5,
{
    match registration {
        Registration::External => 2,
        Registration::Unique => {
            if requires_exact { 4 }
            else if strict { if valid_source { 0 } else { 5 } }
            else if exact && !coordinate { 0 }
            else { 1 }
        }
        _ => 3,
    }
}

pub enum PathRoute { Accept, EntryFailure, Declaration, Describe }

pub enum PathIssue<T> { Shape(T), Outside, Composition }

// SL-000 always blocks. Both SL-015 cases inherit the complete descriptor,
// even when its enum values are not among today's named variants.
pub fn path_metadata<T>(issue: &PathIssue<T>, severity: i32, effect: i32)
    -> (stamp: (i32, i32, i32))
    ensures
        (issue is Shape) ==> stamp == (0i32, 2i32, 1i32),
        !(issue is Shape) ==> stamp == (15i32, severity, effect),
{
    match issue {
        PathIssue::Shape(_) => (0, 2, 1),
        PathIssue::Outside | PathIssue::Composition => (15, severity, effect),
    }
}

// Entry results 0 and 2..5 are terminal even on coordinate paths.
pub fn path_route(entry: u32, reg: bool, exempt: bool, blueprint: u32) -> (route: PathRoute)
    ensures
        (route is EntryFailure) == (entry > 1),
        (route is Declaration) == (entry == 1 && reg),
        (route is Describe) == (entry == 1 && !reg && !exempt && blueprint == 0),
        (route is Accept) == (entry == 0 || (entry == 1 && !reg && (exempt || blueprint != 0))),
{
    if entry > 1 { PathRoute::EntryFailure }
    else if entry == 0 { PathRoute::Accept }
    else if reg { PathRoute::Declaration }
    else if exempt || blueprint != 0 { PathRoute::Accept }
    else { PathRoute::Describe }
}

pub enum AddressCheck { Unknown, Explicit, Inferred, Target }

// Target permissions are queried only after both inverses succeed.
pub fn address_check(described: bool, explicit: bool, parsed: bool, printed: bool,
    same_path: bool) -> (check: AddressCheck)
    ensures
        (check is Unknown) == !described,
        (check is Explicit) == (described && explicit),
        (check is Inferred) == (described && !explicit && !(parsed && printed && same_path)),
        (check is Target) == (described && !explicit && parsed && printed && same_path),
{
    if !described { AddressCheck::Unknown }
    else if explicit { AddressCheck::Explicit }
    else if !parsed || !printed || !same_path { AddressCheck::Inferred }
    else { AddressCheck::Target }
}
}
