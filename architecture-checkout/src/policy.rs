//! Executed by both enumerators. The adapters supply decoded records and OS observations.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (yes: bool)
    ensures yes == (a@ == b@)
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant i <= a.len(), a.len() == b.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

pub fn lookup(keys: &[&[u8]], path: &[u8]) -> (hit: Option<usize>)
    ensures match hit {
        Some(i) => i < keys.len() && keys@[i as int]@ == path@
            && forall|j:int| 0 <= j < i ==> #[trigger] keys@[j]@ != path@,
        None => forall|j:int| 0 <= j < keys.len() ==> #[trigger] keys@[j]@ != path@,
    }
{
    let mut i = 0;
    while i < keys.len()
        invariant i <= keys.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] keys@[j]@ != path@,
        decreases keys.len() - i,
    {
        if equal(keys[i], path) { return Some(i); }
        i += 1;
    }
    None
}

pub fn declared(path: &[u8], prefix: &[u8]) -> (yes: bool)
    ensures yes == (prefix.len() < path.len() && path@[prefix.len() as int] == 47
        && forall|i:int| 0 <= i < prefix.len() ==> #[trigger] path@[i] == prefix@[i])
{
    if prefix.len() >= path.len() || path[prefix.len()] != 47 { return false; }
    let mut i = 0;
    while i < prefix.len()
        invariant i <= prefix.len(), prefix.len() < path.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] path@[j] == prefix@[j],
        decreases prefix.len() - i,
    {
        if path[i] != prefix[i] { return false; }
        i += 1;
    }
    true
}

// Same segment automaton as ci-detect's repository_path.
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

pub open spec fn before(a: Seq<u16>, b: Seq<u16>, i: int) -> bool {
    0 <= i <= a.len() && i < b.len() && (i == a.len() || a[i] < b[i])
        && (forall|j:int| 0 <= j < i ==> #[trigger] a[j] == b[j])
}

pub open spec fn less(a: Seq<u16>, b: Seq<u16>) -> bool {
    exists|i:int| #[trigger] before(a, b, i)
}

pub fn ordinal(a: &[u16], b: &[u16]) -> (order: i8)
    ensures (order == 0) == (a@ == b@),
        (order < 0) == less(a@, b@), (order > 0) == less(b@, a@)
{
    let mut i = 0;
    while i < a.len() && i < b.len()
        invariant i <= a.len(), i <= b.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] < b[i] { assert(before(a@, b@, i as int)); return -1; }
        if a[i] > b[i] { assert(before(b@, a@, i as int)); return 1; }
        i += 1;
    }
    if i < b.len() { assert(before(a@, b@, i as int)); -1 }
    else if i < a.len() { assert(before(b@, a@, i as int)); 1 }
    else { assert(a@ =~= b@); 0 }
}

// A true bit marks a name already seen earlier in the concatenation.
// Prove the exact sequence of positions, including its order and multiplicity.
pub open spec fn suffix(same: bool, seen: Seq<bool>, n: nat) -> Seq<usize>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let previous = suffix(same, seen, (n - 1) as nat);
        if same && !seen[n - 1] { previous.push((n - 1) as usize) }
        else { previous }
    }
}

pub fn additions(same: bool, seen: &[bool]) -> (keep: Vec<usize>)
    ensures keep@ == suffix(same, seen@, seen.len() as nat),
        (keep@.len() > 0 ==> same),
        forall|j:int| 0 <= j < keep@.len() ==> #[trigger] keep@[j] < seen.len(),
        forall|j:int| 0 <= j < keep@.len() ==> !seen@[#[trigger] keep@[j] as int],
        forall|j:int, k:int| 0 <= j < k < keep@.len() ==> #[trigger] keep@[j] < #[trigger] keep@[k],
{
    let mut keep: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < seen.len()
        invariant i <= seen.len(), keep@ == suffix(same, seen@, i as nat),
            (keep@.len() > 0 ==> same),
            forall|j:int| 0 <= j < keep@.len() ==> #[trigger] keep@[j] < i,
            forall|j:int| 0 <= j < keep@.len() ==> !seen@[#[trigger] keep@[j] as int],
            forall|j:int, k:int| 0 <= j < k < keep@.len() ==> #[trigger] keep@[j] < #[trigger] keep@[k],
        decreases seen.len() - i,
    {
        if same && !seen[i] { keep.push(i); }
        proof { reveal_with_fuel(suffix, 2); }
        i += 1;
    }
    keep
}

pub fn matches_entry(positive: bool, excluded: bool) -> (counts: bool)
    ensures counts == (positive && !excluded)
{ positive && !excluded }

pub fn unique_coverage(count: usize) -> (ok: bool)
    ensures ok == (count == 1)
{ count == 1 }

pub fn accept_record(fields: usize, stage_zero: bool, occupied: bool) -> (ok: bool)
    ensures ok == (fields == 3 && stage_zero && !occupied)
{ fields == 3 && stage_zero && !occupied }

pub fn mode(plain: bool, executable: bool, link: bool) -> (ok: bool)
    ensures ok == (plain || executable || link)
{ plain || executable || link }

pub fn projected(indexed: bool, released: bool) -> (ok: bool)
    ensures ok == !(indexed && released)
{ !indexed || !released }

pub fn installed(supported: bool, executable: bool, expected: bool) -> (ok: bool)
    ensures ok == (supported && executable == expected)
{ supported && executable == expected }

// File.Exists follows a resolved link for directory classification but
// still reports an unresolved symlink itself as a file on Unix.
pub fn file_exists(resolved: bool, directory: bool, unresolved_link: bool) -> (yes: bool)
    ensures yes == ((resolved && !directory) || (!resolved && unresolved_link))
{ if resolved { !directory } else { unresolved_link } }

// Unix FileInfo reports pipes and sockets as normal for path inventory.
// A body read always requires a regular file.
pub fn supports_file(regular: bool, fifo: bool, socket: bool, body: bool) -> (ok: bool)
    ensures ok == (regular || (!body && (fifo || socket))),
        body && ok ==> regular,
        !body && fifo ==> ok,
{ regular || (!body && (fifo || socket)) }

pub fn present(effective: bool, exists: bool) -> (keep: bool)
    ensures keep == (effective && exists)
{ effective && exists }

pub fn valid_declaration(reserved: bool, policy_path: bool, alias: bool,
                         recursive: bool, directory: bool, ancestor: bool) -> (allowed: bool)
    ensures allowed == !(reserved || policy_path || alias || recursive || (directory && ancestor))
{ !(reserved || policy_path || alias || recursive || (directory && ancestor)) }

pub enum Link { Duplicate, Mismatch, Chain, File, Directory, Accept }

pub fn link(duplicate: bool, exact: bool, chain: bool, directory: bool, target: bool,
            members: bool, invalid_member: bool) -> (result: Link)
    ensures
        (result is Duplicate) == duplicate,
        (result is Mismatch) == (!duplicate && !exact),
        (result is Chain) == (!duplicate && exact && chain),
        (result is File) == (!duplicate && exact && !chain && !directory && !target),
        (result is Directory) == (!duplicate && exact && !chain && directory && (target || !members || invalid_member)),
        (result is Accept) == (!duplicate && exact && !chain &&
            (if directory { !target && members && !invalid_member } else { target }))
{
    if duplicate { Link::Duplicate }
    else if !exact { Link::Mismatch }
    else if chain { Link::Chain }
    else if !directory && !target { Link::File }
    else if directory && (target || !members || invalid_member) { Link::Directory }
    else { Link::Accept }
}

pub fn release_entry(regular: bool, tool: bool, valid: bool) -> (ok: bool)
    ensures ok == (regular && tool && valid)
{ regular && tool && valid }

// Parent flags describe the normal and parent components of an absolute
// path after the Unix root. A parent at the root leaves the root unchanged.
pub open spec fn normalized(parts: Seq<bool>, n: nat) -> Seq<usize>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let kept = normalized(parts, (n - 1) as nat);
        if !parts[n - 1] { kept.push((n - 1) as usize) }
        else if kept.len() > 0 { kept.drop_last() }
        else { kept }
    }
}

pub fn root_parts(parents: &[bool]) -> (kept: Vec<usize>)
    ensures kept@ == normalized(parents@, parents.len() as nat),
        forall|j:int| 0 <= j < kept@.len() ==> #[trigger] kept@[j] < parents.len(),
        forall|j:int| 0 <= j < kept@.len() ==> !parents@[#[trigger] kept@[j] as int],
{
    let mut kept: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < parents.len()
        invariant i <= parents.len(), kept@ == normalized(parents@, i as nat),
            forall|j:int| 0 <= j < kept@.len() ==> #[trigger] kept@[j] < i,
            forall|j:int| 0 <= j < kept@.len() ==> !parents@[#[trigger] kept@[j] as int],
        decreases parents.len() - i,
    {
        if !parents[i] { kept.push(i); }
        else if !kept.is_empty() { kept.pop(); }
        proof { reveal_with_fuel(normalized, 2); }
        i += 1;
    }
    kept
}

// Count JSON container levels in the original bytes, before duplicate keys
// are collapsed. JSON grammar and decoding are checked by serde_json.
pub open spec fn depth_step(state: (nat, bool, bool), b: u8) -> (nat, bool, bool) {
    let (n, quoted, escaped) = state;
    if quoted && escaped { (n, true, false) }
    else if b == 34 { (n, !quoted, false) }
    else if quoted { (n, true, b == 92) }
    else if b == 91 || b == 123 { (n + 1, false, false) }
    else if (b == 93 || b == 125) && n > 0 { ((n - 1) as nat, false, false) }
    else { (n, false, false) }
}

pub open spec fn depth_at(input: Seq<u8>, n: nat) -> (nat, bool, bool)
    decreases n
{
    if n == 0 { (0, false, false) }
    else { depth_step(depth_at(input, (n - 1) as nat), input[n - 1]) }
}

pub fn depth_error(input: &[u8]) -> (at: Option<usize>)
    ensures match at {
        Some(i) => i < input.len() && depth_at(input@, i as nat + 1).0 > 64
            && forall|j:nat| j <= i ==> #[trigger] depth_at(input@, j).0 <= 64,
        None => forall|j:nat| j <= input.len() ==> #[trigger] depth_at(input@, j).0 <= 64,
    }
{
    let mut i = 0;
    let mut level: u8 = 0;
    let mut quoted = false;
    let mut escaped = false;
    while i < input.len()
        invariant i <= input.len(), level <= 64,
            depth_at(input@, i as nat) == (level as nat, quoted, escaped),
            forall|j:nat| j <= i ==> #[trigger] depth_at(input@, j).0 <= 64,
        decreases input.len() - i,
    {
        let b = input[i];
        proof { reveal_with_fuel(depth_at, 2); }
        if quoted {
            if escaped { escaped = false; }
            else if b == 92 { escaped = true; }
            else if b == 34 { quoted = false; }
        } else if b == 34 { quoted = true; }
        else if b == 91 || b == 123 {
            if level == 64 { return Some(i); }
            level += 1;
        } else if (b == 93 || b == 125) && level > 0 { level -= 1; }
        i += 1;
    }
    None
}

pub fn valid_digest(value: &[u8]) -> (ok: bool)
    ensures ok == (value.len() == 64 && forall|i:int| 0 <= i < value.len() ==>
        (48 <= #[trigger] value@[i] <= 57 || 97 <= value@[i] <= 102))
{
    if value.len() != 64 { return false; }
    let mut i = 0;
    while i < value.len()
        invariant i <= value.len(), forall|j:int| 0 <= j < i ==>
            (48 <= #[trigger] value@[j] <= 57 || 97 <= value@[j] <= 102),
        decreases value.len() - i,
    {
        let b = value[i];
        if !matches!(b, 48..=57 | 97..=102) { return false; }
        i += 1;
    }
    true
}

pub enum Probe { Drift, Alias, Directory, Missing, Irregular, Document, File }

pub fn probe(release_ok: bool, link: bool, directory: bool, exists: bool,
             supported: bool, document: bool) -> (step: Probe)
    ensures
        (step is Drift) == !release_ok,
        (step is Alias) == (release_ok && link),
        (step is Directory) == (release_ok && !link && directory),
        (step is Missing) == (release_ok && !link && !directory && !exists),
        (step is Irregular) == (release_ok && !link && !directory && exists && !supported),
        (step is Document) == (release_ok && !link && !directory && exists && supported && document),
        (step is File) == (release_ok && !link && !directory && exists && supported && !document)
{
    if !release_ok { Probe::Drift }
    else if link { Probe::Alias }
    else if directory { Probe::Directory }
    else if !exists { Probe::Missing }
    else if !supported { Probe::Irregular }
    else if document { Probe::Document }
    else { Probe::File }
}

pub enum Part { Reject, Ascend, Descend }
pub fn resolve(parent: bool, descending: bool, depth: usize, literal: bool) -> (step: Part)
    ensures (step is Ascend) == (parent && !descending && depth > 0),
        (step is Descend) == (!parent && literal),
        (step is Reject) == (if parent {descending || depth == 0} else {!literal})
{
    if parent && !descending && depth > 0 { Part::Ascend }
    else if !parent && literal { Part::Descend }
    else { Part::Reject }
}

}
