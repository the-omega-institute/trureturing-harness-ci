//! Executable FILEMAP and domain decisions. Parsers supply the field facts.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Tomlyn basic string: verbatim, four-digit escape, or a short escape byte.
pub fn escape(c: u32) -> (code: u8)
    ensures
        code == 0 <==> 32 <= c && c != 34 && c != 92 && (c < 127 || c > 159),
        code == 1 <==> (c < 32 && c != 8 && c != 9 && c != 10 && c != 12 && c != 13)
            || 127 <= c <= 159,
        code == 98 <==> c == 8, code == 116 <==> c == 9, code == 110 <==> c == 10,
        code == 102 <==> c == 12, code == 114 <==> c == 13,
        code == 34 <==> c == 34, code == 92 <==> c == 92,
        code == 0 || code == 1 || code == 98 || code == 116 || code == 110 ||
            code == 102 || code == 114 || code == 34 || code == 92,
{
    match c {
        8 => 98, 9 => 116, 10 => 110, 12 => 102, 13 => 114, // b, t, n, f, r
        34 => 34, 92 => 92,
        _ if c < 32 || matches!(c, 127..=159) => 1,
        _ => 0,
    }
}

// A projection relaxes byte framing and empty rows only for its own root.
pub fn strict(full: bool, root: bool) -> (yes: bool)
    ensures !yes <==> !full && root
{
    full || !root
}

pub fn framing(strict: bool, bom: bool, lf: bool, cr: bool) -> (error: u8)
    ensures
        error == 0 <==> !strict || (!bom && lf && !cr),
        error == 1 <==> strict && bom,
        error == 2 <==> strict && !bom && (!lf || cr),
{
    if !strict { 0 } else if bom { 1 } else if !lf || cr { 2 } else { 0 }
}


// File rows can tie within one document. Includes and exclusions cannot.
pub fn ordered(names: &[&[u16]], strict: bool) -> (ok: bool)
    ensures
        ok == (forall|i: int| 1 <= i < names.len() ==> (
            if strict { super::finding::before(names@[i - 1]@, #[trigger] names@[i]@) }
            else { !super::finding::before(#[trigger] names@[i]@, names@[i - 1]@) })),
{
    if !strict { return super::ledger_scan::ordered(names); }
    let mut i = 1usize;
    while i < names.len()
        invariant
            1 <= i, strict,
            forall|j: int| 1 <= j < i && j < names.len() ==>
                super::finding::before(names@[j - 1]@, #[trigger] names@[j]@),
        decreases names.len() - i,
    {
        if super::finding::ordinal(names[i - 1], names[i]) != -1 {
            assert(!super::finding::before(names@[i as int - 1]@, names@[i as int]@));
            return false;
        }
        i += 1;
    }
    true
}

// General fields, residence violation or generated projection. A wildcard
// run-local set without an artifact id uses just the general fields.
pub fn entry_shape(local: bool, source: bool, generated: bool, no_id: bool,
                   named: bool, wildcard: bool, violation: bool) -> (shape: u8)
    ensures
        shape <= 2,
        shape == 2 <==> (local && !(generated && no_id && wildcard))
            || (!local && source && generated && named),
        shape == 1 <==> !local && !(source && generated && named) && violation,
        local && generated && no_id && wildcard ==> shape == 0,
{
    if local && generated && no_id && wildcard { 0 }
    else if local || (source && generated && named) { 2 }
    else if violation { 1 }
    else { 0 }
}

pub fn disposition(projection: bool, generated: bool, named: bool, mode: bool,
                   history: bool, ledger: bool, committed_ledger: bool) -> (error: u8)
    ensures
        error == 1 <==> projection && !(generated && named && mode && history),
        error == 2 <==> error != 1 && committed_ledger && !ledger,
        error == 3 <==> error != 1 && !committed_ledger && ledger,
        error == 0 <==> (!projection || (generated && named && mode && history))
            && ledger == committed_ledger,
{
    if projection && !(generated && named && mode && history) { 1 }
    else if committed_ledger && !ledger { 2 }
    else if ledger && !committed_ledger { 3 }
    else { 0 }
}

pub fn link_allowed(reserved: bool, policy: bool, same: bool, descendant: bool,
                    directory: bool, ancestor: bool) -> (allowed: bool)
    ensures !allowed <==> reserved || policy || same || descendant || (directory && ancestor)
{
    !reserved && !policy && !same && !descendant && !(directory && ancestor)
}

pub fn domain_valid(name: bool, level: i32, nonblank: bool) -> (valid: bool)
    ensures valid <==> name && 0 <= level <= 4 && nonblank
{
    name && matches!(level, 0..=4) && nonblank
}

pub fn plain(trimmed: bool, forbidden_character: bool, reserved: bool) -> (valid: bool)
    ensures !valid <==> !trimmed || forbidden_character || reserved
{
    trimmed && !forbidden_character && !reserved
}

}
