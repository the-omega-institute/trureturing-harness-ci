#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror { Blueprint, Evidence }

// SL-004 uses the header of one formal file at a time. A rejected header
// belongs to the header rule and must not produce mirror queries.
pub fn checks(header: bool) -> (order: Vec<Mirror>)
    ensures
        !header ==> order.len() == 0,
        header ==> order@ == seq![Mirror::Blueprint, Mirror::Evidence],
{
    let mut order = Vec::new();
    if header {
        order.push(Mirror::Blueprint);
        order.push(Mirror::Evidence);
    }
    order
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check { Reason, Parse, Lookup, EmptyReason, Invalid, Missing, Accept }

pub open spec fn waiver(value: Seq<u16>, start: Seq<u16>) -> bool {
    value.len() > start.len() && super::bootstrap::occurs(value, start, false, 0)
        && value.last() == 41
}

pub fn classify(value: &[u16], start: &[u16], family: &[u16]) -> (step: Check)
    ensures
        (step == Check::Reason) == waiver(value@, start@),
        step == Check::Reason ==> value.len() > start.len(),
        (step == Check::Parse) == (!waiver(value@, start@)
            && super::bootstrap::occurs(value@, family@, false, 0)),
        step == Check::Reason || step == Check::Parse || step == Check::Invalid,
{
    if value.len() > start.len() && super::bootstrap::matches(value, start, 1, false)
        && value[value.len() - 1] == 41 {
        Check::Reason
    } else if super::bootstrap::matches(value, family, 1, false) {
        Check::Parse
    } else {
        Check::Invalid
    }
}

// The shared GID parser is queried only for the expected family. Only its
// successful result authorizes the subsequent snapshot lookup.
pub fn answer(step: Check, hit: bool) -> (next: Check)
    requires step == Check::Reason || step == Check::Parse || step == Check::Lookup,
    ensures
        (next == Check::EmptyReason) == (step == Check::Reason && !hit),
        (next == Check::Lookup) == (step == Check::Parse && hit),
        (next == Check::Invalid) == (step == Check::Parse && !hit),
        (next == Check::Missing) == (step == Check::Lookup && !hit),
        (next == Check::Accept) == ((step == Check::Reason || step == Check::Lookup) && hit),
{
    match step {
        Check::Reason => if hit { Check::Accept } else { Check::EmptyReason },
        Check::Parse => if hit { Check::Lookup } else { Check::Invalid },
        _ => if hit { Check::Accept } else { Check::Missing },
    }
}

}
