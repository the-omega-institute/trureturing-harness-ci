#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Completed diagnostics: 1 = Block, 2 = other HumanGate, 3 = SL-022 HumanGate.
pub fn fact(rule: i32, effect: i32) -> (value: u8)
    ensures
        (value == 1) == (effect == 1),
        (value == 2) == (effect == 2 && rule != 22),
        (value == 3) == (effect == 2 && rule == 22),
        (value == 0) == (effect != 1 && effect != 2),
        value <= 3,
{
    if effect == 1 { 1 }
    else if effect == 2 { if rule == 22 { 3 } else { 2 } }
    else { 0 }
}

pub open spec fn blocking(facts: Seq<u8>, n: nat) -> Seq<i32>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let previous = blocking(facts, (n - 1) as nat);
        if facts[n - 1] == 1 || facts[n - 1] == 2 {
            previous.push((n - 1) as i32)
        } else { previous }
    }
}

pub open spec fn seen(facts: Seq<u8>, n: int, value: u8) -> bool {
    exists|j: int| 0 <= j < n && #[trigger] facts[j] == value
}

pub fn decide(facts: &[u8]) -> (result: Option<(i32, Vec<i32>)>)
    requires facts.len() <= i32::MAX,
    ensures match result {
        None => exists|i: int| 0 <= i < facts.len() && #[trigger] facts@[i] > 3,
        Some((code, rows)) => {
            &&& forall|i: int| 0 <= i < facts.len() ==> #[trigger] facts@[i] <= 3
            &&& rows@ == blocking(facts@, facts.len() as nat)
            &&& rows.len() <= facts.len()
            &&& code == (if seen(facts@, facts.len() as int, 1) { 5int }
                else if seen(facts@, facts.len() as int, 2) { 1int }
                else if seen(facts@, facts.len() as int, 3) { 3int }
                else { 0int })
        },
    },
{
    let mut rows: Vec<i32> = Vec::new();
    let mut blocked = false;
    let mut annotated = false;
    let mut i = 0usize;
    while i < facts.len()
        invariant
            i <= facts.len() <= i32::MAX,
            forall|j: int| 0 <= j < i ==> #[trigger] facts@[j] <= 3,
            rows@ == blocking(facts@, i as nat), rows.len() <= i,
            blocked == seen(facts@, i as int, 1),
            annotated == seen(facts@, i as int, 3),
            (rows.len() > 0) == (blocked || seen(facts@, i as int, 2)),
        decreases facts.len() - i,
    {
        let fact = facts[i];
        if fact > 3 { return None; }
        if fact == 1 || fact == 2 { rows.push(i as i32); }
        blocked = blocked || fact == 1;
        annotated = annotated || fact == 3;
        proof { reveal_with_fuel(blocking, 2); }
        i += 1;
    }
    // Only Block sets the timing bit. Both kinds of blocking diagnostics exit 1.
    let code = if blocked { 5 } else if !rows.is_empty() { 1 } else if annotated { 3 } else { 0 };
    Some((code, rows))
}

// ReplaceLineEndings consumes CRLF as one break. The two hashes preceding
// an escaped '[' have already been copied and cannot be produced by a break.
pub open spec fn line_prefix(text: Seq<u16>, n: nat) -> Seq<u16>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prev = line_prefix(text, (n - 1) as nat);
        let ch = text[n - 1];
        if ch == 10 && n >= 2 && text[n - 2] == 13 { prev }
        else if ch == 10 || ch == 12 || ch == 13 || ch == 133 || ch == 8232 || ch == 8233 {
            prev.push(32)
        } else if ch == 91 && n >= 3 && text[n - 3] == 35 && text[n - 2] == 35 {
            prev.push(92).push(117).push(48).push(48).push(53).push(66)
        } else { prev.push(ch) }
    }
}

pub fn line(text: &[u16]) -> (out: Vec<u16>)
    ensures out@ == line_prefix(text@, text.len() as nat).push(10),
{
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0usize;
    while i < text.len()
        invariant i <= text.len(), out@ == line_prefix(text@, i as nat),
        decreases text.len() - i,
    {
        let ch = text[i];
        if ch == 91 && i >= 2 && text[i - 2] == 35 && text[i - 1] == 35 {
            // Literal \u005B, without decoding or normalizing the other code units.
            out.push(92);
            out.push(117);
            out.push(48);
            out.push(48);
            out.push(53);
            out.push(66);
        } else if ch == 10 || ch == 12 || ch == 13 || ch == 133 || ch == 8232 || ch == 8233 {
            if ch != 10 || i == 0 || text[i - 1] != 13 { out.push(32); }
        } else {
            out.push(ch);
        }
        proof { reveal_with_fuel(line_prefix, 2); }
        i += 1;
    }
    out.push(10);
    out
}

}
