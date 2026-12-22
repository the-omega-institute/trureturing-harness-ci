#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub open spec fn continuation(b: u8) -> bool {
    65 <= b <= 90 || 97 <= b <= 122 || 48 <= b <= 57 || b == 95
}

pub fn segment(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && 65 <= bytes@[0] <= 90
        && forall|i: int| 1 <= i < bytes@.len() ==> continuation(#[trigger] bytes@[i])),
{
    if bytes.is_empty() || bytes[0] < 65 || bytes[0] > 90 { return false; }
    let mut i = 1;
    while i < bytes.len()
        invariant
            1 <= i <= bytes.len(),
            forall|j: int| 1 <= j < i ==> continuation(#[trigger] bytes@[j]),
        decreases bytes.len() - i,
    {
        let b = bytes[i];
        if !matches!(b, 65..=90 | 97..=122 | 48..=57 | 95) { return false; }
        i += 1;
    }
    true
}

// Report paths take precedence over the program-only lakefile exclusion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { Other, Report, Internal, Inspector, Interface }

pub fn source(report: bool, lean: bool, lakefile: bool,
    internal: bool, inspector: bool, interface: bool) -> (kind: Source)
    ensures
        (kind == Source::Report) == report,
        (kind == Source::Internal) == (!report && lean && !lakefile && internal),
        (kind == Source::Inspector) == (!report && lean && !lakefile && !internal && inspector),
        (kind == Source::Interface) == (!report && lean && !lakefile && !internal && !inspector && interface),
        (kind == Source::Other) == (!report && (!lean || lakefile || !(internal || inspector || interface))),
{
    if report { Source::Report }
    else if !lean || lakefile { Source::Other }
    else if internal { Source::Internal }
    else if inspector { Source::Inspector }
    else if interface { Source::Interface }
    else { Source::Other }
}

// A removed record with no surviving owner contributes no seed. A present
// record without a usable owner is an error, even if no other file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frozen { Skip, Invalid, Propagate, Inspect }

pub fn frozen(owner: bool, present: bool, report: bool, both_read: bool) -> (step: Frozen)
    ensures
        (step == Frozen::Skip) == (!owner && !present),
        (step == Frozen::Invalid) == (!owner && present),
        (step == Frozen::Propagate) == (owner && !(report && both_read)),
        (step == Frozen::Inspect) == (owner && report && both_read),
{
    if !owner {
        if present { Frozen::Invalid } else { Frozen::Skip }
    } else if report && both_read { Frozen::Inspect }
    else { Frozen::Propagate }
}

// UtilitySyntax needs kind and basis in front, then a strictly ordered
// subsequence of instance, premises, result, claim. Unknown keys map to 6.
pub fn utility_fields(keys: &[usize]) -> (ok: bool)
    ensures ok == (keys.len() >= 2 && keys@[0] == 0 && keys@[1] == 1
        && forall|i:int| 0 <= i < keys@.len() ==> (#[trigger] keys@[i] < 6
            && (i == 0 || keys@[i-1] < keys@[i]))),
{
    keys.len() >= 2 && keys[0] == 0 && keys[1] == 1 && super::manifest_order(keys, 6)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affected { Target, Program, Missing, Removed }

pub fn affected(source: Source, frozen: bool) -> (action: Affected)
    ensures
        (action == Affected::Target) == (source == Source::Report),
        (action == Affected::Program) == (source != Source::Report && source != Source::Other),
        (action == Affected::Missing) == (source == Source::Other && frozen),
        (action == Affected::Removed) == (source == Source::Other && !frozen),
{
    match source {
        Source::Report => Affected::Target,
        Source::Other => if frozen { Affected::Missing } else { Affected::Removed },
        _ => Affected::Program,
    }
}

pub fn include_debt(targets: usize, present: bool) -> (add: bool)
    ensures add == (targets > 0 && present),
{
    targets != 0 && present
}

pub fn annotation_candidate(before: &[u8], after: &[u8]) -> (inspect: bool)
    ensures inspect == (before@ != after@),
{
    !super::report_bytes_equal(before, after)
}

}
