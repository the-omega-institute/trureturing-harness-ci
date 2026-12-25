//! SL-031 producer projection, authored theorem selection and binding evidence.
use super::lean_report::MaterialFault;
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
// Assess catches EndOfStreamException and IOException, as well as
// ArgumentOutOfRangeException. InvalidDataException and overflow escape.
pub fn observe_material(fault: MaterialFault) -> (observe: bool)
    ensures
        observe == (fault is ShortRead || fault is InvalidCount || fault is InvalidOffset),
        (fault is Other) ==> !observe,
{
    match fault {
        MaterialFault::ShortRead | MaterialFault::InvalidCount | MaterialFault::InvalidOffset => true,
        MaterialFault::Other => false,
    }
}

pub fn producer(pin: bool, added: bool, owner: bool, d5: bool, reg: bool, changed: bool)
    -> (selected: bool)
    ensures selected == (if pin { added && owner && d5 } else { (d5 || reg) && changed }),
{
    if pin { added && owner && d5 } else { (d5 || reg) && changed }
}

pub fn authored(theorem: bool, included: bool, private_name: bool, source: bool,
    refutation: bool, previous: bool) -> (selected: bool)
    ensures selected == (theorem && included && !private_name && source && !refutation && !previous),
{
    theorem && included && !private_name && source && !refutation && !previous
}

// Each assessment governs exactly one owner. An address disagreement is
// retained whenever either address selects the owner.
pub fn record(source: bool, module: bool, source_match: bool, module_match: bool)
    -> (keep: bool)
    ensures keep == ((!source && !module) || (source && source_match) || (module && module_match)),
{
    (!source && !module) || (source && source_match) || (module && module_match)
}

pub fn state_scope(operand: bool, binder: u32, scope: u32, last: i32) -> (ok: bool)
    ensures ok == (if operand { binder == 0 && last < scope as int }
        else { binder < scope && last < binder as int }),
{
    if operand { binder == 0 && (last as i64) < scope as i64 }
    else { binder < scope && (last as i64) < binder as i64 }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Emission { Undeclared, Evidence, Declared }

pub fn emission(slots: bool, undeclared: bool, validated: bool, certificate: bool)
    -> (e: Emission)
    ensures
        (e is Undeclared) == (!slots || undeclared),
        (e is Declared) == (slots && !undeclared && validated && certificate),
        (e is Evidence) == (slots && !undeclared && (!validated || !certificate)),
{
    if !slots || undeclared { Emission::Undeclared }
    else if validated && certificate { Emission::Declared }
    else { Emission::Evidence }
}
}
