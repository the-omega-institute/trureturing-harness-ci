#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::bootstrap::matches;

verus! {

// Same ordinals as the scanner's AddressSlot.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    None, Entry, CoverageList, CoverageEntry, CoverageGid,
    Receipts, ReceiptList, ReceiptEntry, ReceiptGid,
    Workflow, WorkflowJobs, WorkflowJob, WorkflowSteps, WorkflowStep, WorkflowStepScalar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key { Coverage, Receipts, Scribe, Gid, Jobs, Steps, Label, Other }

pub open spec fn direct(path: Seq<u16>, prefix: Seq<u16>) -> bool {
    super::bootstrap::occurs(path, prefix, false, 0)
        && forall|i: int| prefix.len() <= i < path.len() ==> path[i] != 47
}

fn child_path(path: &[u16], prefix: &[u16]) -> (r: bool)
    ensures r == direct(path@, prefix@),
{
    if !matches(path, prefix, 1, false) { return false; }
    let mut i = prefix.len();
    while i < path.len()
        invariant
            prefix.len() <= i <= path.len(),
            forall|j: int| prefix.len() <= j < i ==> path@[j] != 47,
        decreases path.len() - i,
    {
        if path[i] == 47 { return false; }
        i += 1;
    }
    true
}

pub fn yaml_root(path: &[u16], tools: &[u16], github: &[u16]) -> (r: Slot)
    ensures
        (r == Slot::Workflow) == (direct(path@, tools@) || direct(path@, github@)),
        r == Slot::Workflow || r == Slot::Entry,
{
    if child_path(path, tools) || child_path(path, github) { Slot::Workflow } else { Slot::Entry }
}

// JsonValueKind.Object = 1, Array = 2, String = 3. A job key may be arbitrary.
pub fn property(parent: Slot, key: Key, kind: i32) -> (r: Slot)
    ensures
        (r == Slot::CoverageList) == (parent == Slot::Entry && key == Key::Coverage),
        (r == Slot::Receipts) == (parent == Slot::Entry && key == Key::Receipts),
        (r == Slot::ReceiptList) == (parent == Slot::Receipts && key == Key::Scribe),
        (r == Slot::CoverageGid) == (parent == Slot::CoverageEntry && key == Key::Gid),
        (r == Slot::ReceiptGid) == (parent == Slot::ReceiptEntry && key == Key::Gid),
        (r == Slot::WorkflowJobs) == (parent == Slot::Workflow && key == Key::Jobs && kind == 1),
        (r == Slot::WorkflowJob) == (parent == Slot::WorkflowJobs && kind == 1),
        (r == Slot::WorkflowSteps) == (parent == Slot::WorkflowJob && key == Key::Steps && kind == 2),
        (r == Slot::WorkflowStepScalar) == (parent == Slot::WorkflowStep && key == Key::Label && kind == 3),
        r != Slot::Entry && r != Slot::CoverageEntry && r != Slot::ReceiptEntry &&
            r != Slot::Workflow && r != Slot::WorkflowStep,
{
    match (parent, key) {
        (Slot::Entry, Key::Coverage) => Slot::CoverageList,
        (Slot::Entry, Key::Receipts) => Slot::Receipts,
        (Slot::Receipts, Key::Scribe) => Slot::ReceiptList,
        (Slot::CoverageEntry, Key::Gid) => Slot::CoverageGid,
        (Slot::ReceiptEntry, Key::Gid) => Slot::ReceiptGid,
        (Slot::Workflow, Key::Jobs) if kind == 1 => Slot::WorkflowJobs,
        (Slot::WorkflowJobs, _) if kind == 1 => Slot::WorkflowJob,
        (Slot::WorkflowJob, Key::Steps) if kind == 2 => Slot::WorkflowSteps,
        (Slot::WorkflowStep, Key::Label) if kind == 3 => Slot::WorkflowStepScalar,
        _ => Slot::None,
    }
}

pub fn element(parent: Slot, kind: i32) -> (r: Slot)
    ensures
        (r == Slot::CoverageEntry) == (parent == Slot::CoverageList && kind == 1),
        (r == Slot::ReceiptEntry) == (parent == Slot::ReceiptList),
        (r == Slot::WorkflowStep) == (parent == Slot::WorkflowSteps && kind == 1),
        r == Slot::None || r == Slot::CoverageEntry || r == Slot::ReceiptEntry || r == Slot::WorkflowStep,
{
    match parent {
        Slot::CoverageList if kind == 1 => Slot::CoverageEntry,
        Slot::ReceiptList => Slot::ReceiptEntry,
        Slot::WorkflowSteps if kind == 1 => Slot::WorkflowStep,
        _ => Slot::None,
    }
}

} // verus!
