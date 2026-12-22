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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionFile { Null, Bytes, Missing }

pub fn projection_file(input: bool, projects: bool, producer: bool, read: bool) -> (action: ProjectionFile)
    ensures
        (action == ProjectionFile::Null) == !(input || projects || producer),
        (action == ProjectionFile::Bytes) == ((input || projects || producer) && read),
        (action == ProjectionFile::Missing) == ((input || projects || producer) && !read),
{
    if !(input || projects || producer) { ProjectionFile::Null }
    else if read { ProjectionFile::Bytes }
    else { ProjectionFile::Missing }
}

// A byte outside ASCII cannot decode to a letter of the two allowed
// responses or a line ending, even with UTF-8 replacement enabled.
pub open spec fn answer(bytes: Seq<u8>, word: Seq<u8>) -> bool {
    bytes.len() >= word.len()
    && (forall|i: int| 0 <= i < word.len() ==> #[trigger] bytes[i] == word[i])
    && (forall|i: int| word.len() <= i < bytes.len() ==> #[trigger] bytes[i] == 13 || bytes[i] == 10)
}

fn accepts(bytes: &[u8], word: &[u8]) -> (ok: bool)
    ensures ok == answer(bytes@, word@),
{
    if bytes.len() < word.len() { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant
            i <= bytes.len(), word.len() <= bytes.len(),
            forall|j:int| 0 <= j < i && j < word.len() ==> #[trigger] bytes@[j] == word@[j],
            forall|j:int| word.len() <= j < i ==> #[trigger] bytes@[j] == 13 || bytes@[j] == 10,
        decreases bytes.len() - i,
    {
        if i < word.len() {
            if bytes[i] != word[i] { return false; }
        } else if bytes[i] != 13 && bytes[i] != 10 { return false; }
        i += 1;
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionReply { Exit, Affected, Unaffected, Invalid }

// Literal ASCII true and false, including only trailing CR and LF.
pub fn projection_reply(code: i32, output: &[u8]) -> (step: ProjectionReply)
    ensures
        (step == ProjectionReply::Exit) == (code != 0),
        (step == ProjectionReply::Affected) == (code == 0 && answer(output@, seq![116u8, 114u8, 117u8, 101u8])),
        (step == ProjectionReply::Unaffected) == (code == 0 && answer(output@, seq![102u8, 97u8, 108u8, 115u8, 101u8])),
        (step == ProjectionReply::Invalid) == (code == 0
            && !answer(output@, seq![116u8, 114u8, 117u8, 101u8])
            && !answer(output@, seq![102u8, 97u8, 108u8, 115u8, 101u8])),
{
    if code != 0 { ProjectionReply::Exit }
    else if accepts(output, &[116, 114, 117, 101]) {
        assert(output[0] == 116);
        ProjectionReply::Affected
    }
    else if accepts(output, &[102, 97, 108, 115, 101]) { ProjectionReply::Unaffected }
    else { ProjectionReply::Invalid }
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
// Check each include after exclusions. A required registration is empty
// even if a previous, overlapping include already contributed a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration { EmptyRequired, Invalid(usize), Accepted }

pub fn dependency_registration(optional: bool, lean: &[bool]) -> (result: Registration)
    ensures
        (result is EmptyRequired) == (!optional && lean.len() == 0),
        (result is Accepted) == ((optional || lean.len() > 0)
            && forall|i: int| 0 <= i < lean.len() ==> #[trigger] lean@[i]),
        match result {
            Registration::Invalid(index) => index < lean.len() && !lean@[index as int]
                && forall|i: int| 0 <= i < index ==> #[trigger] lean@[i],
            _ => true,
        },
{
    if !optional && lean.is_empty() { return Registration::EmptyRequired; }
    match super::first_missing_input(lean) {
        Some(index) => Registration::Invalid(index),
        None => Registration::Accepted,
    }
}

// Root declarations contribute every reference in declaration order. A
// transitive refutation contributes only its claim when it has a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportReferences { All, Claim, None }

pub fn report_references(root: bool, refutes: bool, result: bool, claim: bool)
    -> (choice: ReportReferences)
    ensures
        (choice is All) == root,
        (choice is Claim) == (!root && refutes && result && claim),
        (choice is None) == (!root && !(refutes && result && claim)),
{
    if root { ReportReferences::All }
    else if refutes && result && claim { ReportReferences::Claim }
    else { ReportReferences::None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportImport { Follow, Missing, External }

pub fn report_import(registered: bool, repository: bool) -> (action: ReportImport)
    ensures
        (action is Follow) == registered,
        (action is Missing) == (!registered && repository),
        (action is External) == (!registered && !repository),
{
    if registered { ReportImport::Follow }
    else if repository { ReportImport::Missing }
    else { ReportImport::External }
}
}
