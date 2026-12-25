//! Executable FILEMAP and domain decisions. Parsers supply the field facts.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// 0 omits unread auxiliary data, 1 indexes the raw bytes, 2 rejects.
pub fn snapshot_input(read: bool, historical: u32) -> (decision: u8)
    ensures
        decision == 0 <==> !read && historical != 0,
        decision == 1 <==> read,
        decision == 2 <==> !read && historical == 0,
        decision <= 2,
{
    if read { 1 } else if historical != 0 { 0 } else { 2 }
}

pub fn lower_hex(n: u8) -> (c: u8)
    requires n <= 15,
    ensures
        n < 10 ==> c == 48 + n && 48 <= c <= 57,
        n >= 10 ==> c == 87 + n && 97 <= c <= 102,
{
    if n < 10 { 48 + n } else { 87 + n }
}

pub fn hex_pair(byte: u8) -> (pair: (u8, u8))
    ensures
        pair.0 == if byte / 16 < 10 { 48 + byte / 16 } else { 87 + byte / 16 },
        pair.1 == if byte % 16 < 10 { 48 + byte % 16 } else { 87 + byte % 16 },
{
    (lower_hex(byte / 16), lower_hex(byte % 16))
}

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

// Printable ASCII which cannot begin a TOML key, header or comment.
pub fn unexpected_key_byte(c: u8) -> (bad: bool)
    ensures
        bad <==> 33 <= c <= 126
            && !(48 <= c <= 57 || 65 <= c <= 90 || 97 <= c <= 122)
            && c != 34 && c != 35 && c != 39 && c != 45 && c != 91 && c != 95,
{
    matches!(c, 33 | 36..=38 | 40..=44 | 46..=47 | 58..=64 | 92..=94 | 96 | 123..=126)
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

// Both writes have completed before this check, even on semantic failure.
pub fn structured_fixed_point(first: &[u8], semantic: bool, second: &[u8]) -> (ok: bool)
    ensures ok == (semantic && first@ == second@),
{
    semantic && super::report_bytes_equal(first, second)
}

pub fn plain(trimmed: bool, forbidden_character: bool, reserved: bool) -> (valid: bool)
    ensures !valid <==> !trimmed || forbidden_character || reserved
{
    trimmed && !forbidden_character && !reserved
}

}
