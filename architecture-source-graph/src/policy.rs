//! Executed directly by the source graph. Syntax and name decoding are trusted.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

/// A qualified declaring type and a zero or one argument static signature.
/// Empty parameter bytes mean no parameters.
#[derive(Clone, Copy)]
pub struct Signature<'a> {
    pub owner: &'a [u8],
    pub name: &'a [u8],
    pub parameter: &'a [u8],
    pub result: &'a [u8],
    pub path: &'a [u8],
    pub private: bool,
}

#[derive(Clone, Copy)]
pub enum Query<'a> {
    Definition { name: &'a [u8] },
    Reference {
        receiver: &'a [u8], name: &'a [u8], parameter: &'a [u8],
    },
}

fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a@ == b@),
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

// Lowercase ".scribe.cs", compared ordinally.
pub open spec fn suffix_bytes() -> Seq<u8> {
    seq![46u8,115,99,114,105,98,101,46,99,115]
}

fn scribe(path: &[u8]) -> (yes: bool)
    ensures yes == (path.len() >= 10 && path@.skip(path.len() - 10) == suffix_bytes()),
{
    let suffix = [46u8, 115, 99, 114, 105, 98, 101, 46, 99, 115];
    assert(suffix@ =~= suffix_bytes());
    if path.len() < suffix.len() { return false; }
    let start = path.len() - suffix.len();
    let mut i = 0;
    while i < suffix.len()
        invariant
            i <= suffix.len(), start + suffix.len() == path.len(),
            suffix@ == suffix_bytes(),
            forall|j: int| 0 <= j < i ==> path@[start + j] == #[trigger] suffix@[j],
        decreases suffix.len() - i,
    {
        assert(path@.skip(start as int)[i as int] == path@[start + i]);
        if path[start + i] != suffix[i] {
            assert(path@.skip(start as int) != suffix@);
            return false;
        }
        i += 1;
    }
    assert(path@.skip(start as int) =~= suffix@);
    true
}

pub open spec fn accepts(d: Signature, q: Query) -> bool {
    match q {
        Query::Definition { name } =>
            d.name@ == name@ && !(d.path.len() >= 10 && d.path@.skip(d.path.len() - 10) == suffix_bytes()),
        Query::Reference { receiver, name, parameter } =>
            d.owner@ == receiver@ && d.name@ == name@ && d.parameter@ == parameter@,
    }
}

fn matches(d: Signature, q: Query) -> (ok: bool)
    ensures ok == accepts(d, q),
{
    match q {
        Query::Definition { name } => equal(d.name, name) && !scribe(d.path),
        Query::Reference { receiver, name, parameter } =>
            equal(d.owner, receiver) && equal(d.name, name) && equal(d.parameter, parameter),
    }
}

/// Check the unique candidate only after matching the receiver and parameters.
/// Neither access nor return type may break a tie between declarations.
pub fn compatible(d: Signature, caller: &[u8], result: &[u8]) -> (ok: bool)
    ensures ok == (d.result@ == result@ && (!d.private || caller@ == d.owner@)),
{
    equal(d.result, result) && (!d.private || equal(caller, d.owner))
}

/// Preserve all matching declaration identities, including duplicates.
pub fn select(defs: &[Signature], q: Query) -> (out: Vec<usize>)
    ensures
        forall|i: int| #![trigger out@[i]] 0 <= i < out.len() ==>
            out@[i] < defs.len() && accepts(defs@[out@[i] as int], q),
        forall|i: int, j: int| 0 <= i < j < out.len() ==> out@[i] < out@[j],
        forall|i: int| #![trigger defs@[i]] 0 <= i < defs.len() ==> (accepts(defs@[i], q) ==> out@.contains(i as usize)),
{
    let mut found = Vec::<usize>::new();
    let mut n = 0;
    while n < defs.len()
        invariant
            n <= defs.len(),
            forall|i: int| #![trigger found@[i]] 0 <= i < found.len() ==>
                found@[i] < n && accepts(defs@[found@[i] as int], q),
            forall|i: int, j: int| 0 <= i < j < found.len() ==> found@[i] < found@[j],
            forall|i: int| #![trigger defs@[i]] 0 <= i < n ==> (accepts(defs@[i], q) ==> found@.contains(i as usize)),
        decreases defs.len() - n,
    {
        if matches(defs[n], q) {
            let ghost before = found@;
            found.push(n);
            assert(found@[before.len() as int] == n);
            assert forall|j: int| #![trigger defs@[j]] 0 <= j < n && accepts(defs@[j], q)
                implies found@.contains(j as usize) by {
                assert(before.contains(j as usize));
                let k = choose|k: int| 0 <= k < before.len() && before[k] == j;
                assert(found@[k] == j);
            }
            assert(found@.contains(n));
        }
        n += 1;
    }
    found
}

pub fn unique(indices: &[usize]) -> (id: Option<usize>)
    ensures id.is_some() == (indices.len() == 1),
        id.is_some() ==> id.unwrap() == indices@[0],
{
    if indices.len() == 1 { Some(indices[0]) } else { None }
}

/// Project exactly those sites bound to the chosen declaration index.
/// The caller sorts and deduplicates these paths for diagnostics.
pub fn project<'a>(sites: &[(&'a str, usize)], target: usize) -> (out: Vec<&'a str>)
    ensures
        forall|i: int| #![trigger sites@[i]] 0 <= i < sites.len() && sites@[i].1 == target
            ==> out@.contains(sites@[i].0),
        forall|j: int| #![trigger out@[j]] 0 <= j < out.len() ==> sites@.contains((out@[j], target)),
{
    let mut paths = Vec::<&str>::new();
    let mut n = 0;
    while n < sites.len()
        invariant
            n <= sites.len(),
            forall|i: int| #![trigger sites@[i]] 0 <= i < n && sites@[i].1 == target
                ==> paths@.contains(sites@[i].0),
            forall|j: int| #![trigger paths@[j]] 0 <= j < paths.len() ==> sites@.contains((paths@[j], target)),
        decreases sites.len() - n,
    {
        if sites[n].1 == target {
            let ghost before = paths@;
            assert(sites@[n as int] == (sites@[n as int].0, target));
            assert(sites@.contains((sites@[n as int].0, target)));
            paths.push(sites[n].0);
            assert(paths@[before.len() as int] == sites@[n as int].0);
            assert(paths@.contains(sites@[n as int].0));
            assert forall|i: int| #![trigger sites@[i]] 0 <= i < n && sites@[i].1 == target
                implies paths@.contains(sites@[i].0) by {
                assert(before.contains(sites@[i].0));
                let k = choose|k: int| 0 <= k < before.len() && before[k] == sites@[i].0;
                assert(paths@[k] == sites@[i].0);
            }
        }
        n += 1;
    }
    paths
}

/// Produce a failure exactly for a failed Contains or DoesNotContain assertion.
pub fn failed(paths: &[&[u8]], wanted: &[u8], positive: bool) -> (failure: bool)
    ensures failure == (positive != (exists|i: int| #![trigger paths@[i]@] 0 <= i < paths.len() && paths@[i]@ == wanted@)),
{
    let mut i = 0;
    while i < paths.len()
        invariant
            i <= paths.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] paths@[j]@ != wanted@,
        decreases paths.len() - i,
    {
        if equal(paths[i], wanted) {
            assert(paths@[i as int]@ == wanted@);
            return !positive;
        }
        i += 1;
    }
    positive
}

// "class_declaration" in the parser's node-kind vocabulary.
pub open spec fn class_kind() -> Seq<u8> {
    seq![99, 108, 97, 115, 115, 95, 100, 101, 99, 108, 97, 114, 97, 116, 105, 111, 110]
}

/// The index has already checked the namespace or containing definition,
/// file identity, decoded name and arity. Ordinary classes share a symbol
/// even when the compiler diagnoses a missing partial modifier.
pub fn merge_parts(a: bool, b: bool, kind: &[u8], other: &[u8], parameters_match: bool)
    -> (merge: bool)
    ensures merge == (kind@ == other@ && parameters_match
        && ((a && b) || kind@ == class_kind())),
{
    let class = [99, 108, 97, 115, 115, 95, 100, 101, 99, 108, 97, 114, 97, 116, 105, 111, 110];
    assert(class@ =~= class_kind());
    parameters_match && equal(kind, other) && ((a && b) || equal(kind, &class))
}

/// Declaration grouping precedes visibility. Once a source has a local
/// group, its subsequent declarations join that group. A file declaration
/// can join an ordinary group only when its first part is in this source.
pub fn declaration_group(
    local: Option<usize>, ordinary: Option<usize>, file: bool, same_source: bool,
) -> (prior: Option<usize>)
    ensures
        local.is_some() ==> prior == local,
        local.is_none() && file && !same_source ==> prior.is_none(),
        local.is_none() && (!file || same_source) ==> prior == ordinary,
{
    if local.is_some() { local }
    else if file && !same_source { None }
    else { ordinary }
}

/// A group that acquired file scope can no longer shadow metadata globally.
pub fn ordinary_slot(source: usize, local: bool, metadata: Option<usize>) -> (slot: Option<usize>)
    ensures slot == (if local { metadata } else { Some(source) }),
{
    if local { metadata } else { Some(source) }
}

/// A file definition shadows the ordinary name only in its own source.
pub fn visible(local: Option<usize>, ordinary: Option<usize>) -> (result: Option<usize>)
    ensures result == (if local.is_some() { local } else { ordinary }),
{
    if local.is_some() { local } else { ordinary }
}

/// Project exact matches to the input order without collapsing any sites.
pub fn occurrences(exact: &[bool]) -> (out: Vec<usize>)
    ensures
        forall|i: int| #![trigger out@[i]] 0 <= i < out.len() ==>
            out@[i] < exact.len() && exact@[out@[i] as int],
        forall|i: int, j: int| 0 <= i < j < out.len() ==> out@[i] < out@[j],
        forall|i: int| #![trigger exact@[i]] 0 <= i < exact.len() ==> (exact@[i] ==> out@.contains(i as usize)),
{
    let mut found = Vec::<usize>::new();
    let mut n = 0;
    while n < exact.len()
        invariant
            n <= exact.len(),
            forall|i: int| #![trigger found@[i]] 0 <= i < found.len() ==>
                found@[i] < n && exact@[found@[i] as int],
            forall|i: int, j: int| 0 <= i < j < found.len() ==> found@[i] < found@[j],
            forall|i: int| #![trigger exact@[i]] 0 <= i < n ==> (exact@[i] ==> found@.contains(i as usize)),
        decreases exact.len() - n,
    {
        if exact[n] {
            let ghost before = found@;
            found.push(n);
            assert(found@[before.len() as int] == n);
            assert forall|j: int| #![trigger exact@[j]] 0 <= j < n && exact@[j]
                implies found@.contains(j as usize) by {
                assert(before.contains(j as usize));
                let k = choose|k: int| 0 <= k < before.len() && before[k] == j;
                assert(found@[k] == j);
            }
            assert(found@.contains(n));
        }
        n += 1;
    }
    found
}

/// Count occurrences, never distinct signatures. Missing or unsupported
/// applicability information cannot imply a null symbol.
pub fn exact_member(indices: &[usize], complete: bool) -> (resolution: Option<Option<usize>>)
    ensures
        resolution.is_some() == (complete && indices.len() > 0),
        resolution.is_some() ==> (resolution.unwrap().is_none() == (indices.len() > 1)),
        resolution.is_some() && resolution.unwrap().is_some() ==>
            resolution.unwrap().unwrap() == indices@[0],
{
    if !complete || indices.is_empty() { None } else { Some(unique(indices)) }
}

/// A source interface implementation can be used for conversion only
/// when the definition is known and is not ref-like.
pub fn source_interface(ref_like: Option<bool>) -> (eligible: bool)
    ensures eligible == (ref_like == Some(false)),
{
    match ref_like {
        Some(marked) => !marked,
        None => false,
    }
}

/// Interface membership requires separate evidence that conversion is
/// allowed. Identity is independent of boxing, including for out arguments.
pub fn extension_argument(
    out: bool, argument_out: bool, identity: bool, interface: bool, eligible: bool,
) -> (ok: bool)
    ensures
        ok == (out == argument_out && (identity || (!out && interface && eligible))),
        !eligible && !identity ==> !ok,
{
    out == argument_out && (identity || (!out && interface && eligible))
}

/// All supplied positions must apply, including the last one.
pub fn extension_signature(arity: usize, count: usize, applied: &[bool]) -> (ok: bool)
    ensures ok == (arity == count && arity == applied.len() && forall|i: int| 0 <= i < applied.len() ==> applied@[i]),
{
    if arity != count || arity != applied.len() { return false; }
    let mut i = 0;
    while i < applied.len()
        invariant i <= applied.len(), forall|j: int| 0 <= j < i ==> applied@[j],
        decreases applied.len() - i,
    {
        if !applied[i] { return false; }
        i += 1;
    }
    true
}

/// The supported overload tier has one signature. Keep every occurrence.
pub fn extension_choice(count: usize, applicable: bool) -> (unique: Option<bool>)
    ensures
        unique.is_some() == (applicable && count > 0),
        unique == Some(true) <==> applicable && count == 1,
        unique == Some(false) <==> applicable && count > 1,
{
    if applicable && count > 0 { Some(count == 1) } else { None }
}

/// A global alias retains the resolved target. Opening a type with
/// file-local components would import its members into other sources.
pub fn reject_global_import(alias: bool, contains_local: bool) -> (reject: bool)
    ensures reject == (contains_local && !alias),
{
    !alias && contains_local
}

/// Compare syntax tree identities only for a file-local named target.
pub fn alias_visible(local: bool, origin: usize, caller: usize) -> (visible: bool)
    ensures visible == (!local || origin == caller),
{
    if local { origin == caller } else { true }
}

pub fn import_target(alias: bool, is_static: bool, namespace: bool) -> (ok: bool)
    ensures ok == (if alias { !is_static } else { is_static != namespace }),
{
    if alias { !is_static } else { namespace != is_static }
}

/// At one lookup level, repeated imports of one symbol are harmless.
/// No choice is permitted between distinct identities.
pub fn one_symbol(candidates: &[usize]) -> (out: Option<usize>)
    ensures
        out.is_some() == (candidates.len() > 0 &&
            forall|j: int| 0 <= j < candidates.len() ==> #[trigger] candidates@[j] == candidates@[0]),
        out.is_some() ==> out.unwrap() == candidates@[0],
{
    if candidates.is_empty() { return None; }
    let first = candidates[0];
    let mut i = 1;
    while i < candidates.len()
        invariant
            1 <= i <= candidates.len(), first == candidates@[0],
            forall|j: int| 0 <= j < i ==> #[trigger] candidates@[j] == first,
        decreases candidates.len() - i,
    {
        if candidates[i] != first {
            assert(candidates@[i as int] != candidates@[0]);
            return None;
        }
        i += 1;
    }
    Some(first)
}

/// An implemented interface contributes no inherited class members.
/// A nested record may also derive from the enclosing record which
/// the lexical walk already checks. Two missing IDs never suffice.
pub fn witness_base(interface: bool, record: bool, base: Option<u64>, parent: Option<u64>)
    -> (clear: bool)
    ensures clear == (interface || (record && base.is_some() && base == parent)),
{
    interface || (record && base.is_some() && base == parent)
}

/// A competing value rules out expression evidence. Type-only positions
/// are independent of that value. Preserve the original source ID.
pub fn witness_target(id: u64, exact: bool, expression: bool, local: bool)
    -> (result: Option<u64>)
    ensures
        result.is_some() == (exact && !(expression && local)),
        result.is_some() ==> result.unwrap() == id,
{
    if exact && (!expression || !local) { Some(id) } else { None }
}

/// The census inspects the direct element type, independently of array rank.
pub fn string_array(framework_string: bool, array_layers: usize) -> (yes: bool)
    ensures yes == (framework_string && array_layers == 1),
{
    framework_string && array_layers == 1
}

/// Compare positions in the active type modifier list. An unsupported
/// order must fail before it can supply a declaration identity.
pub fn supported_file_order(first_partial: Option<usize>, last_file: Option<usize>)
    -> (supported: bool)
    ensures supported == (first_partial.is_none() || last_file.is_none()
        || last_file.unwrap() < first_partial.unwrap()),
{
    match (first_partial, last_file) {
        (Some(p), Some(f)) => f < p,
        _ => true,
    }
}

/// A modifier is active only when every enclosing literal condition holds.
pub fn active_modifier(conditions: &[bool]) -> (active: bool)
    ensures active == (forall|i: int| 0 <= i < conditions.len() ==> #[trigger] conditions@[i]),
{
    let mut n = 0;
    while n < conditions.len()
        invariant
            n <= conditions.len(),
            forall|i: int| 0 <= i < n ==> #[trigger] conditions@[i],
        decreases conditions.len() - n,
    {
        if !conditions[n] {
            assert(!conditions@[n as int]);
            return false;
        }
        n += 1;
    }
    true
}

/// Only the exact unescaped contextual keyword designates the root.
pub fn global_root(token: &[u8]) -> (root: bool)
    ensures root == (token@ == seq![103u8,108,111,98,97,108]),
{
    let keyword = [103u8,108,111,98,97,108];
    assert(keyword@ =~= seq![103u8,108,111,98,97,108]);
    equal(token, &keyword)
}

/// The declaration query retains instance methods too.
pub fn collect_main(entries_only: bool, is_static: bool) -> (keep: bool)
    ensures keep == (!entries_only || is_static),
{
    !entries_only || is_static
}

/// Only the first parameter of a selected ordinary static method can
/// introduce a traditional receiver in the entry projection.
pub fn entry_receiver(entries_only: bool, first_ordinary: bool, count: usize, out: bool) -> (allow: bool)
    ensures allow == (entries_only && first_ordinary && count == 1 && !out),
{
    entries_only && first_ordinary && count == 1 && !out
}

/// Only entry parameters with no other passing mode may unwrap a scoped value.
pub fn scoped_value(entries_only: bool, wrapped: bool, has_mode: bool) -> (unwrap: bool)
    ensures unwrap == (entries_only && wrapped && !has_mode),
{
    entries_only && wrapped && !has_mode
}

/// Distinguish an omitted modifier from each accessible declaration form.
/// An inaccessible or conflicting part cannot be cleared by a later part.
#[derive(Clone, Copy, Default)]
pub struct NestedAccess {
    pub public: bool,
    pub internal: bool,
    pub protected_internal: bool,
    pub restricted: bool,
}

pub fn add_access(previous: NestedAccess, public: bool, internal: bool, protected: bool, private: bool)
    -> (next: NestedAccess)
    ensures
        next.public == (previous.public || public),
        next.internal == (previous.internal || (internal && !protected)),
        next.protected_internal == (previous.protected_internal || (internal && protected)),
        next.restricted == (previous.restricted || private || (protected && !internal)),
        !public && !internal && !protected && !private ==> next == previous,
{
    NestedAccess {
        public: previous.public || public,
        internal: previous.internal || (internal && !protected),
        protected_internal: previous.protected_internal || (internal && protected),
        restricted: previous.restricted || private || (protected && !internal),
    }
}

/// Interface members default to public only without explicit access.
pub fn nested_visible(a: NestedAccess, interface_owner: bool) -> (visible: bool)
    ensures
        a.restricted ==> !visible,
        a.public && (a.internal || a.protected_internal) ==> !visible,
        a.internal && a.protected_internal ==> !visible,
        !a.restricted ==> visible == (
            (a.public && !a.internal && !a.protected_internal) ||
            (!a.public && a.internal && !a.protected_internal) ||
            (!a.public && !a.internal && a.protected_internal) ||
            (!a.public && !a.internal && !a.protected_internal && interface_owner)
        ),
{
    if a.restricted { return false; }
    if a.public { return !a.internal && !a.protected_internal; }
    if a.internal { return !a.protected_internal; }
    a.protected_internal || interface_owner
}

/// No inactive or unconfirmed region can contain a nested type witness.
pub fn active_type_site(byte: usize, excluded: &[(usize, usize)]) -> (active: bool)
    ensures active == (forall|i: int| #![trigger excluded@[i]] 0 <= i < excluded.len()
        ==> byte < excluded@[i].0 || excluded@[i].1 <= byte),
{
    let mut i = 0;
    while i < excluded.len()
        invariant
            i <= excluded.len(),
            forall|j: int| #![trigger excluded@[j]] 0 <= j < i
                ==> byte < excluded@[j].0 || excluded@[j].1 <= byte,
        decreases excluded.len() - i,
    {
        let (start, end) = excluded[i];
        if start <= byte && byte < end {
            assert(excluded@[i as int] == (start, end));
            return false;
        }
        i += 1;
    }
    true
}

/// A restricted declaration requires its actual owner in the lexical chain.
/// A primary constructor's parameter type precedes its own type body.
pub fn nested_type_use(
    explicit: bool, primary: bool, owner: Option<u64>, scopes: &[u64],
) -> (allowed: bool)
    ensures allowed == (explicit && (exists|i: int| 0 <= i < scopes.len()
        && (!primary || i > 0) && owner == Some(#[trigger] scopes@[i]))),
{
    if !explicit { return false; }
    let mut i = 0;
    while i < scopes.len()
        invariant
            explicit,
            i <= scopes.len(),
            forall|j: int| 0 <= j < i && (!primary || j > 0)
                ==> owner != Some(#[trigger] scopes@[j]),
        decreases scopes.len() - i,
    {
        if (!primary || i > 0) && owner == Some(scopes[i]) {
            assert(exists|j: int| 0 <= j < scopes.len()
                && (!primary || j > 0) && owner == Some(#[trigger] scopes@[j])) by {
                assert(owner == Some(scopes@[i as int]));
            }
            return true;
        }
        i += 1;
    }
    false
}

/// The entry query must immediately validate all compilation-wide imports.
pub fn defer_import(synthetic: bool, global: bool) -> (defer: bool)
    ensures defer == !(synthetic || global),
{
    !synthetic && !global
}

/// Scope zero holds the compilation-wide imports. The local route starts
/// at the declaration and reaches zero by following every parent edge.
pub fn local_route(parents: &[usize], scope: usize) -> (out: Option<Vec<usize>>)
    ensures
        out.is_some() ==> ({
            let path = out.unwrap()@;
            &&& (path.len() == 0 <==> scope == 0)
            &&& path.len() > 0 ==> path[0] == scope
            &&& forall|k: int| 0 <= k < path.len() ==> {
                let node = #[trigger] path[k];
                &&& 0 < node < parents.len()
                &&& parents@[node as int] < node
                &&& parents@[node as int] == if k+1 < path.len() { path[k+1] } else { 0usize }
            }
        }),
        out.is_none() ==> scope >= parents.len() ||
            exists|k: int| 0 < k < parents.len() && #[trigger] parents@[k] >= k,
{
    let mut path: Vec<usize> = Vec::new();
    let mut i = scope;
    while i > 0
        invariant
            i <= scope,
            path.len() == 0 ==> i == scope,
            path.len() > 0 ==> path@[0] == scope && scope > 0,
            forall|k: int| 0 <= k < path.len() ==> {
                let node = #[trigger] path@[k];
                &&& 0 < node < parents.len()
                &&& parents@[node as int] < node
                &&& parents@[node as int] == if k+1 < path.len() { path@[k+1] } else { i }
            },
        decreases i,
    {
        if i >= parents.len() { return None; }
        if parents[i] >= i {
            assert(parents@[i as int] >= i);
            return None;
        }
        path.push(i);
        i = parents[i];
    }
    Some(path)
}

/// Only a literal field token in property expression context is contextual.
pub fn backing_field(property: bool, head: &[u8]) -> (backing: bool)
    ensures backing == (property && head@ == seq![102u8,105,101,108,100]),
{
    let keyword = [102u8,105,101,108,100];
    assert(keyword@ =~= seq![102u8,105,101,108,100]);
    property && equal(head, &keyword)
}

/// Lookup has already considered the current type's parameters.
pub fn skip_body(primary: bool, declaring: Option<usize>, current: usize) -> (skip: bool)
    ensures skip == (primary && declaring == Some(current)),
{
    primary && match declaring {
        Some(id) => id == current,
        None => false,
    }
}

/// The caller authenticates the inventories. Both projections must be
/// present and the occupied roots must cover every positive public name.
pub fn reference_coverage(names: usize, roots: usize, well_formed: bool, covered: bool) -> (ok: bool)
    ensures ok == (names > 0 && roots > 0 && well_formed && covered),
{
    names != 0 && roots != 0 && well_formed && covered
}

/// In decoded UTF-8 only supplementary scalars contain a byte >= 0xf0.
/// Syntax supplies the keyword classification of the original token.
pub fn census_identifier(decoded: &[u8], keyword: bool) -> (accepted: bool)
    ensures accepted == (!keyword && (forall|i: int| 0 <= i < decoded.len() ==> #[trigger] decoded@[i] < 0xf0)),
{
    if keyword { return false; }
    let mut i = 0;
    while i < decoded.len()
        invariant
            i <= decoded.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] decoded@[j] < 0xf0,
        decreases decoded.len() - i,
    {
        if decoded[i] >= 0xf0 {
            assert(decoded@[i as int] >= 0xf0);
            return false;
        }
        i += 1;
    }
    true
}

/// Only a plain file-level namespace import can use a negative lookup.
pub fn missing_import(
    file_level: bool, global: bool, is_static: bool, alias: bool,
    plain: bool, source: bool, metadata: bool,
) -> (absent: bool)
    ensures absent == (file_level && !global && !is_static && !alias && plain && !source && !metadata),
{
    file_level && plain && !(global || is_static || alias || source || metadata)
}

/// Path and identifier start have already selected a candidate record.
pub fn exact_segment(
    directive: usize, actual: usize, end: usize, actual_end: usize,
) -> (matches: bool)
    ensures matches == (directive == actual && end == actual_end),
{
    directive == actual && end == actual_end
}

pub fn receiver_clear(local: bool, members_clear: bool) -> (ok: bool)
    ensures ok == (!local && members_clear),
{
    !local && members_clear
}

pub fn literal_value(named: bool, by_reference: bool, encoded: bool) -> (ok: bool)
    ensures ok == (!named && !by_reference && !encoded),
{
    !(named || by_reference || encoded)
}

} // verus!

#[path = "policy/extension_witness.rs"]
pub(crate) mod extension_witness;
