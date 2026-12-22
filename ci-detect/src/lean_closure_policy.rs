#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportZone { Short, Frontier, Assumptions, Certificates, Stratum(u16), Other }

// The root tests for the frontier component anywhere in the target path.
// Ordinary sources compare just the second component after checking depth.
pub fn import_allowed(root: bool, contains_frontier: bool, source: ImportZone, target: ImportZone)
    -> (allowed: bool)
    ensures
        root ==> (allowed == !contains_frontier),
        !root ==> (allowed == (
            !(source is Short) && !(target is Short) && (
                source is Frontier ||
                (source is Certificates && (target is Stratum || target is Assumptions)) ||
                (source is Stratum && (target is Assumptions ||
                    (target is Stratum && target->Stratum_0 <= source->Stratum_0)))
            ))),
{
    if root { return !contains_frontier; }
    match (source, target) {
        (ImportZone::Short, _) | (_, ImportZone::Short) => false,
        (ImportZone::Frontier, _) => true,
        (ImportZone::Certificates, ImportZone::Stratum(_)) |
        (ImportZone::Certificates, ImportZone::Assumptions) |
        (ImportZone::Stratum(_), ImportZone::Assumptions) => true,
        (ImportZone::Stratum(from), ImportZone::Stratum(to)) => to <= from,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFinding { Missing, Forbidden, None }

pub fn import_finding(present: bool, allowed: bool) -> (finding: ImportFinding)
    ensures
        (finding is Missing) == !present,
        (finding is Forbidden) == (present && !allowed),
        (finding is None) == (present && allowed),
{
    if !present { ImportFinding::Missing }
    else if !allowed { ImportFinding::Forbidden }
    else { ImportFinding::None }
}

pub fn missing_owner(scoped: bool, nonempty: bool, registered: bool, present: bool)
    -> (missing: bool)
    ensures missing == (scoped && nonempty && registered && !present),
{
    scoped && nonempty && registered && !present
}

pub fn report_sorry(frontier: bool, reg: bool, found: bool) -> (emit: bool)
    ensures emit == (found && (!frontier || reg)),
{
    found && (reg || !frontier)
}

pub fn unexpected(sorry: bool, direct: bool, registered: bool, standard: bool) -> (extra: bool)
    ensures extra == (!sorry && !direct && !registered && !standard),
{
    !(sorry || direct || registered || standard)
}

// SL-020 emits inspection failure alone, otherwise direct violations before extra closure.
pub fn axiom_findings(failed: bool, owner: bool, direct: bool, extra: bool)
    -> (order: Vec<u8>)
    ensures
        failed ==> order@ == seq![1u8],
        !failed && !owner && direct && extra ==> order@ == seq![2u8, 3u8],
        !failed && !owner && direct && !extra ==> order@ == seq![2u8],
        !failed && (owner || !direct) && extra ==> order@ == seq![3u8],
        !failed && (owner || !direct) && !extra ==> order.len() == 0,
{
    let mut order = Vec::new();
    if failed { order.push(1); }
    else {
        if !owner && direct { order.push(2); }
        if extra { order.push(3); }
    }
    order
}

pub fn report_member(root: bool, d5: bool, reg: bool, lean: bool) -> (member: bool)
    ensures member == (root || (d5 && lean) || (reg && lean)),
{
    root || ((d5 || reg) && lean)
}

pub fn prerequisites(source: bool, report: bool, bytes: bool) -> (status: i32)
    ensures
        (status == 1) == !source,
        (status == 2) == (source && !report),
        (status == 3) == (source && report && !bytes),
        (status == 0) == (source && report && bytes),
{
    if !source { 1 } else if !report { 2 } else if !bytes { 3 } else { 0 }
}

// The previous reader uses .NET Char.IsWhiteSpace on UTF-16 code units.
pub open spec fn space(c: u16) -> bool {
    9 <= c <= 13 || c == 32 || c == 133 || c == 160 || c == 5760 ||
    8192 <= c <= 8202 || c == 8232 || c == 8233 || c == 8239 || c == 8287 || c == 12288
}

pub fn nonblank(value: &[u16]) -> (valid: bool)
    ensures valid == (exists|i: int| 0 <= i < value.len() && !space(#[trigger] value@[i])),
{
    let mut i = 0;
    while i < value.len()
        invariant
            i <= value.len(),
            forall|j: int| 0 <= j < i ==> space(#[trigger] value@[j]),
        decreases value.len() - i,
    {
        let c = value[i];
        if !((9 <= c && c <= 13) || c == 32 || c == 133 || c == 160 || c == 5760 ||
            (8192 <= c && c <= 8202) || c == 8232 || c == 8233 || c == 8239 || c == 8287 || c == 12288) {
            assert(!space(value@[i as int]));
            return true;
        }
        i += 1;
    }
    false
}

pub fn address(value: &[u16]) -> (valid: bool)
    ensures valid == ((value.len() == 71 || (value.len() == 72 && value@[71] == 10))
        && value@[0] == 115 && value@[1] == 104 && value@[2] == 97 && value@[3] == 50
        && value@[4] == 53 && value@[5] == 54 && value@[6] == 58
        && forall|i: int| 7 <= i < 71 ==>
            (48 <= #[trigger] value@[i] <= 57 || 97 <= value@[i] <= 102)),
{
    // The original ^sha256:[0-9a-f]{64}$ accepts one final LF.
    if value.len() != 71 && !(value.len() == 72 && value[71] == 10) { return false; }
    if value[0] != 115 || value[1] != 104 || value[2] != 97 || value[3] != 50
        || value[4] != 53 || value[5] != 54 || value[6] != 58 { return false; }
    let mut i = 7;
    while i < 71
        invariant
            7 <= i <= 71, value.len() >= 71,
            forall|j: int| 7 <= j < i ==>
                (48 <= #[trigger] value@[j] <= 57 || 97 <= value@[j] <= 102),
        decreases 71 - i,
    {
        let c = value[i];
        if !((48 <= c && c <= 57) || (97 <= c && c <= 102)) { return false; }
        i += 1;
    }
    true
}

}
