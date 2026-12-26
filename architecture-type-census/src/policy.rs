//! Production decisions over ordered observations. Parsing and I/O are outside the proof.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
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

pub open spec fn at(text: &[u8], needle: Seq<u8>, start: int) -> bool {
    &&& 0 <= start && start + needle.len() <= text.len()
    &&& forall|j: int| 0 <= j < needle.len() ==> text@[start + j] == #[trigger] needle[j]
}

fn matches_at(text: &[u8], needle: &[u8], start: usize) -> (ok: bool)
    ensures ok == at(text, needle@, start as int),
{
    if start > text.len() || needle.len() > text.len() - start { return false; }
    let mut j = 0;
    while j < needle.len()
        invariant
            j <= needle.len(), start + needle.len() <= text.len(),
            forall|k: int| 0 <= k < j ==> text@[start + k] == #[trigger] needle@[k],
        decreases needle.len() - j,
    {
        if text[start + j] != needle[j] { return false; }
        j += 1;
    }
    true
}

pub fn selected(path: &[u8]) -> (take: bool)
    ensures take == at(path, ".cs".spec_bytes(), path.len() - 3),
{
    path.len() >= 3 && matches_at(path, ".cs".as_bytes(), path.len() - 3)
}

pub fn production(path: &[u8]) -> (yes: bool)
    ensures yes == (at(path, "tools/StrataLint.Cli/".spec_bytes(), 0)
        || at(path, "tools/StrataLint.Engine/".spec_bytes(), 0)
        || at(path, "tools/StrataLint.Scribe/".spec_bytes(), 0)),
{
    matches_at(path, "tools/StrataLint.Cli/".as_bytes(), 0)
        || matches_at(path, "tools/StrataLint.Engine/".as_bytes(), 0)
        || matches_at(path, "tools/StrataLint.Scribe/".as_bytes(), 0)
}

pub fn test_path(path: &[u8]) -> (yes: bool)
    ensures yes == at(path, "tools/tests/".spec_bytes(), 0),
{
    matches_at(path, "tools/tests/".as_bytes(), 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationKind { BaseType, Delegate, ExtensionGrouping }

pub fn candidate(path: &[u8], kind: DeclarationKind) -> (take: bool)
    ensures take == (!matches!(kind, DeclarationKind::ExtensionGrouping)
        && (at(path, "tools/StrataLint.Cli/".spec_bytes(), 0)
            || at(path, "tools/StrataLint.Engine/".spec_bytes(), 0)
            || at(path, "tools/StrataLint.Scribe/".spec_bytes(), 0))),
{
    !matches!(kind, DeclarationKind::ExtensionGrouping) && production(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    NamedType(u64),
    AliasToType(u64),
    Other,
}

/// Provider IDs denote original source definitions in this compilation.
/// Synthesized groups have a separate ID range.
pub fn source_id(id: u64, definitions: usize) -> (ok: bool)
    ensures ok == (id < definitions),
{
    (id as u128) < (definitions as u128)
}

#[derive(Clone, Copy)]
pub enum Role { Pattern, Call, Other }

/// A name in a pattern slot introduces subpatterns. An ordinary call
/// resets the context for its arguments. Only unescaped nameof has the
/// operator role when the grammar reports a positional pattern.
pub fn invocation_role(pattern: bool, name: bool, function: &[u8]) -> (role: Role)
    ensures
        matches!(role, Role::Call) == (!(pattern && name) || function@ == "nameof".spec_bytes()),
        matches!(role, Role::Pattern) == (pattern && name && function@ != "nameof".spec_bytes()),
{
    if !pattern || !name || equal(function, "nameof".as_bytes()) {
        Role::Call
    } else {
        Role::Pattern
    }
}

pub fn child_role(parent: Role, pattern: bool, slot: bool) -> (role: Role)
    ensures
        matches!(role, Role::Pattern) == (pattern || (slot && matches!(parent, Role::Pattern))),
        !matches!(role, Role::Call),
{
    if pattern || (slot && matches!(parent, Role::Pattern)) {
        Role::Pattern
    } else {
        Role::Other
    }
}

/// Only an ordinary positional value or matching out argument can use
/// the bounded static extension query.
pub fn positional(named: bool, other_mode: bool, out: bool, supplied_out: bool) -> (ok: bool)
    ensures ok == (!named && !other_mode && out == supplied_out),
{
    !named && !other_mode && out == supplied_out
}

/// An alias declaration names the target type on its right hand side.
/// The alias identifier itself and later alias uses are separate sites.
pub fn import_reference(is_static: bool, alias: bool, original: Option<u64>)
    -> (name: Option<Name>)
    ensures name == match original {
        Some(id) if is_static != alias => Some(Name::NamedType(id)),
        _ => None,
    },
{
    match (is_static, alias, original) {
        (true, false, Some(id)) | (false, true, Some(id)) => Some(Name::NamedType(id)),
        _ => None,
    }
}

/// Project only a confirmed original source identity. The caller must
/// propagate lookup errors before this decision.
pub fn graph_name(alias: bool, source: Option<u64>) -> (name: Name)
    ensures
        referenced_type_spec(name) == source,
        matches!(name, Name::AliasToType(_)) == (alias && source.is_some()),
        matches!(name, Name::Other) == source.is_none(),
{
    match source {
        Some(id) if alias => Name::AliasToType(id),
        Some(id) => Name::NamedType(id),
        None => Name::Other,
    }
}

/// A negative answer covers one nonempty identifier in its directive.
pub fn same_segment(ordered: bool, same_file: bool, site: (usize, usize, usize),
    expected: (usize, usize, usize)) -> (yes: bool)
    ensures yes == (ordered && same_file && site.0 < site.1 && site.1 < site.2
        && site == expected),
{
    ordered && same_file && site.0 < site.1 && site.1 < site.2
        && site.0 == expected.0 && site.1 == expected.1 && site.2 == expected.2
}

pub open spec fn referenced_type_spec(name: Name) -> Option<u64> {
    match name {
        Name::NamedType(t) => Some(t),
        Name::AliasToType(t) => Some(t),
        Name::Other => None,
    }
}

pub fn referenced_type(name: Name) -> (id: Option<u64>)
    ensures id == referenced_type_spec(name),
{
    match name {
        Name::NamedType(t) | Name::AliasToType(t) => Some(t),
        Name::Other => None,
    }
}

pub fn extension(reduced: Option<u64>, is_extension: bool, owner: Option<u64>)
    -> (target: Option<u64>)
    ensures target == if reduced.is_some() { reduced } else if is_extension { owner } else { None },
{
    match reduced {
        Some(t) => Some(t),
        None => if is_extension { owner } else { None },
    }
}

/// The lexical chain starts at the call site and includes synthesized groupings.
pub fn external(outer: u64, enclosing: &[u64]) -> (yes: bool)
    ensures yes == (forall|j: int| 0 <= j < enclosing.len() ==> #[trigger] enclosing@[j] != outer),
{
    let mut i = 0;
    while i < enclosing.len()
        invariant
            i <= enclosing.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] enclosing@[j] != outer,
        decreases enclosing.len() - i,
    {
        if enclosing[i] == outer { return false; }
        i += 1;
    }
    true
}

/// Facts for each method returned by GetMembers("Main") on the merged symbol.
#[derive(Debug, Clone, Copy)]
pub struct Main {
    pub is_static: bool,
    pub is_public: bool,
    pub returns_void: bool,
    pub returns_int32: bool,
    pub parameter_count: usize,
    pub first_is_string_array: bool,
}

pub fn runtime(method: Main, return_name: &[u8]) -> (yes: bool)
    ensures yes == (method.is_static && method.is_public
        && (method.returns_void || method.returns_int32 || return_name@ == "Task".spec_bytes())
        && (method.parameter_count == 0
            || (method.parameter_count == 1 && method.first_is_string_array))),
{
    method.is_static && method.is_public
        && (method.returns_void || method.returns_int32 || equal(return_name, "Task".as_bytes()))
        && (method.parameter_count == 0
            || (method.parameter_count == 1 && method.first_is_string_array))
}

fn all(flags: &[bool]) -> (yes: bool)
    ensures yes == (forall|j: int| 0 <= j < flags.len() ==> #[trigger] flags@[j]),
{
    let mut i = 0;
    while i < flags.len()
        invariant
            i <= flags.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] flags@[j],
        decreases flags.len() - i,
    {
        if !flags[i] { return false; }
        i += 1;
    }
    true
}

pub open spec fn needs_finding(entry: bool, paths: Seq<bool>) -> bool {
    !entry && (forall|j: int| 0 <= j < paths.len() ==> #[trigger] paths[j])
}

/// With the declaration set fixed, further reference observations can
/// only remove findings. This also covers a runtime entry with no uses.
pub proof fn stable_witness(entry: bool, known: Seq<bool>, extra: Seq<bool>)
    requires !needs_finding(entry, known),
    ensures !needs_finding(entry, known + extra),
{
    if !entry {
        let j = choose|j: int| 0 <= j < known.len() && !#[trigger] known[j];
        assert((known + extra)[j] == known[j]);
    }
}

pub fn report(entry: bool, test_paths: &[bool]) -> (yes: bool)
    ensures yes == needs_finding(entry, test_paths@),
{
    !entry && all(test_paths)
}

pub fn allowed(name: &[u8]) -> (yes: bool)
    ensures yes == (name@ == "StrataLint.Scribe.QuestPdfWriter".spec_bytes()),
{
    equal(name, "StrataLint.Scribe.QuestPdfWriter".as_bytes())
}

pub enum Verdict { Pass, Fail, Incomplete }

/// One flag per distinct production candidate in declaration order.
/// Missing evidence for a use can only affect uncovered candidates.
pub fn decide(expected: usize, covered: &[bool], unresolved: bool) -> (v: Verdict)
    ensures
        matches!(v, Verdict::Pass) == (expected == covered.len() && forall|j: int|
            0 <= j < expected ==> #[trigger] covered@[j]),
        matches!(v, Verdict::Fail) == (expected == covered.len() && !unresolved && exists|j: int|
            0 <= j < expected && !#[trigger] covered@[j]),
        matches!(v, Verdict::Incomplete) == (expected != covered.len() || (unresolved && exists|j: int|
            0 <= j < covered.len() && !#[trigger] covered@[j])),
{
    if expected != covered.len() { Verdict::Incomplete }
    else if all(covered) { Verdict::Pass }
    else if unresolved { Verdict::Incomplete }
    else { Verdict::Fail }
}

} // verus!
