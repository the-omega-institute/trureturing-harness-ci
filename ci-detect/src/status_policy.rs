#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::bootstrap::matches_at;
#[cfg(verus_keep_ghost)]
use super::{bootstrap::occurs, lean_closure::space};

verus! {

// Prefixes are ordinal. Only the fixed English literals have case variants
// under the CLR invariant regular expression (one UTF-16 unit at a time).
pub open spec fn one_of(text: Seq<u16>, start: int, words: Seq<Vec<u16>>, ignore: bool) -> bool {
    exists|k: int| 0 <= k < words.len() && #[trigger] occurs(text, words[k]@, ignore, start)
}

pub fn any_at(text: &[u16], start: usize, words: &[Vec<u16>], ignore: bool) -> (hit: bool)
    requires start <= text.len(),
    ensures hit == one_of(text@, start as int, words@, ignore),
{
    let mut k = 0;
    while k < words.len()
        invariant
            start <= text.len(), k <= words.len(),
            forall|j: int| 0 <= j < k ==> !#[trigger] occurs(text@, words@[j]@, ignore, start as int),
        decreases words.len() - k,
    {
        let word = &words[k];
        if word.len() <= text.len() - start && matches_at(text, word, ignore, start) {
            assert(occurs(text@, words@[k as int]@, ignore, start as int));
            return true;
        }
        k += 1;
    }
    false
}

// The six SL-006 roots include the trailing slash. Prefixes are case sensitive.
pub fn scope(path: &[u16]) -> (selected: bool)
    ensures selected == (
        occurs(path@, seq![68u16, 53, 47], false, 0) ||
        occurs(path@, seq![66u16, 108, 117, 101, 112, 114, 105, 110, 116, 47], false, 0) ||
        occurs(path@, seq![69u16, 118, 105, 100, 101, 110, 99, 101, 47], false, 0) ||
        occurs(path@, seq![76u16, 105, 98, 114, 97, 114, 121, 47], false, 0) ||
        occurs(path@, seq![80u16, 97, 112, 101, 114, 115, 47], false, 0) ||
        occurs(path@, seq![67u16, 104, 114, 111, 110, 105, 99, 108, 101, 47], false, 0)
    ),
{
    let d5 = [68u16, 53, 47];
    let blueprint = [66u16, 108, 117, 101, 112, 114, 105, 110, 116, 47];
    let evidence = [69u16, 118, 105, 100, 101, 110, 99, 101, 47];
    let library = [76u16, 105, 98, 114, 97, 114, 121, 47];
    let papers = [80u16, 97, 112, 101, 114, 115, 47];
    let chronicle = [67u16, 104, 114, 111, 110, 105, 99, 108, 101, 47];
    super::bootstrap::matches(path, &d5, 1, false)
        || super::bootstrap::matches(path, &blueprint, 1, false)
        || super::bootstrap::matches(path, &evidence, 1, false)
        || super::bootstrap::matches(path, &library, 1, false)
        || super::bootstrap::matches(path, &papers, 1, false)
        || super::bootstrap::matches(path, &chronicle, 1, false)
}

// \s* consumes exactly the CLR whitespace run on each side of the colon.
pub open spec fn after_spaces(s: Seq<u16>, i: int) -> int
    decreases s.len() - i
{
    if 0 <= i < s.len() && space(s[i]) { after_spaces(s, i + 1) } else { i }
}

fn skip_spaces(s: &[u16], start: usize) -> (end: usize)
    requires start <= s.len(),
    ensures start <= end <= s.len(), end == after_spaces(s@, start as int),
{
    let mut i = start;
    while i < s.len()
        invariant
            start <= i <= s.len(),
            after_spaces(s@, start as int) == after_spaces(s@, i as int),
        decreases s.len() - i,
    {
        let c = s[i];
        if !matches!(c, 9..=13 | 32 | 133 | 160 | 5760 | 8192..=8202
            | 8232 | 8233 | 8239 | 8287 | 12288) {
            return i;
        }
        i += 1;
    }
    i
}

// Ledger matches are unanchored. Capture the eight code units only,
// including the first four digits of a longer decimal sequence.
pub open spec fn task_at(s: Seq<u16>, i: int, code: int) -> bool {
    0 <= i && i + 4 < code && code + 8 <= s.len()
        && s[i] == 84 && s[i + 1] == 65 && s[i + 2] == 83 && s[i + 3] == 75
        && code == after_spaces(s, i + 4)
        && s[code] == 68 && s[code + 1] == 53 && s[code + 2] == 45 && s[code + 3] == 84
        && 48 <= s[code + 4] <= 57 && 48 <= s[code + 5] <= 57
        && 48 <= s[code + 6] <= 57 && 48 <= s[code + 7] <= 57
}

fn capture(s: &[u16], i: usize) -> (pos: Option<usize>)
    requires i <= s.len(),
    ensures
        match pos {
            Some(k) => task_at(s@, i as int, k as int),
            None => forall|k: int| !#[trigger] task_at(s@, i as int, k),
        },
{
    if s.len() - i < 4 || s[i] != 84 || s[i + 1] != 65 || s[i + 2] != 83 || s[i + 3] != 75 {
        return None;
    }
    let k = skip_spaces(s, i + 4);
    if k == i + 4 || s.len() - k < 8 || s[k] != 68 || s[k + 1] != 53
        || s[k + 2] != 45 || s[k + 3] != 84
        || !matches!(s[k + 4], 48..=57) || !matches!(s[k + 5], 48..=57)
        || !matches!(s[k + 6], 48..=57) || !matches!(s[k + 7], 48..=57) {
        return None;
    }
    Some(k)
}

pub fn next_task(s: &[u16], start: usize) -> (pos: Option<usize>)
    requires start <= s.len(),
    ensures
        match pos {
            Some(k) => start < k && k + 8 <= s.len()
                && exists|i: int| start <= i && #[trigger] task_at(s@, i, k as int)
                    && (forall|j: int, p: int| start <= j < i ==> !#[trigger] task_at(s@, j, p)),
            None => forall|j: int, p: int| start <= j ==> !#[trigger] task_at(s@, j, p),
        },
{
    let mut i = start;
    while i < s.len()
        invariant
            start <= i <= s.len(),
            forall|j: int, p: int| start <= j < i ==> !#[trigger] task_at(s@, j, p),
        decreases s.len() - i,
    {
        if let Some(k) = capture(s, i) {
            assert(task_at(s@, i as int, k as int));
            return Some(k);
        }
        i += 1;
    }
    None
}

pub struct Clause {
    pub label: Vec<u16>,
    pub values: Vec<Vec<u16>>,
}

pub open spec fn labelled(s: Seq<u16>, i: int, clause: &Clause, chinese: bool) -> bool {
    let colon = after_spaces(s, i + clause.label.len());
    occurs(s, clause.label@, !chinese, i) && 0 <= colon < s.len()
        && (s[colon] == 58 || (chinese && s[colon] == 65306))
        && one_of(s, after_spaces(s, colon + 1), clause.values@, !chinese)
}

fn label_at(s: &[u16], i: usize, clause: &Clause, chinese: bool) -> (hit: bool)
    requires i < s.len(),
    ensures hit == labelled(s@, i as int, clause, chinese),
{
    let label = &clause.label;
    if label.len() > s.len() - i || !matches_at(s, label, !chinese, i) { return false; }
    let colon = skip_spaces(s, i + label.len());
    if colon == s.len() || !(s[colon] == 58 || (chinese && s[colon] == 65306)) { return false; }
    any_at(s, skip_spaces(s, colon + 1), &clause.values, !chinese)
}

pub struct Pattern {
    pub english: Clause,
    pub chinese: Clause,
    pub bracketed: Vec<Vec<u16>>,
}

pub open spec fn badge_at(s: Seq<u16>, i: int, p: &Pattern) -> bool {
    labelled(s, i, &p.english, false) || labelled(s, i, &p.chinese, true)
        || one_of(s, i, p.bracketed@, false)
}

// Regex.IsMatch is unanchored. A single match anywhere suffices, with
// neither a word boundary nor whitespace inside a bracketed literal.
pub fn badge(s: &[u16], p: &Pattern) -> (hit: bool)
    ensures hit == (exists|i: int| 0 <= i < s.len() && #[trigger] badge_at(s@, i, p)),
{
    let mut i = 0;
    while i < s.len()
        invariant
            i <= s.len(),
            forall|j: int| 0 <= j < i ==> !#[trigger] badge_at(s@, j, p),
        decreases s.len() - i,
    {
        if label_at(s, i, &p.english, false) || label_at(s, i, &p.chinese, true)
            || any_at(s, i, &p.bracketed, false) {
            assert(badge_at(s@, i as int, p));
            return true;
        }
        i += 1;
    }
    false
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Path, Text, Emit, Done }

pub fn next(step: Step, hit: bool) -> (out: Step)
    ensures
        (out == Step::Text) == (step == Step::Path && hit),
        (out == Step::Emit) == (step == Step::Text && hit),
        (out == Step::Done) == (!hit || step == Step::Emit || step == Step::Done),
        out != Step::Path,
{
    match step {
        Step::Path if hit => Step::Text,
        Step::Text if hit => Step::Emit,
        _ => Step::Done,
    }
}

}
