//! Production decisions on decoded XML, UTF-16 path units and declaration facts.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

pub fn source(path: &[u8]) -> (take: bool)
    ensures take == at(path@, path.len() - ".cs".spec_bytes().len(), ".cs".spec_bytes()),
{
    let suffix = ".cs".as_bytes();
    path.len() >= suffix.len() && matches_at(path, path.len() - suffix.len(), suffix)
}

pub fn parse_source(path: &[u8], mentions_target: bool) -> (take: bool)
    ensures take == (mentions_target ||
        !at(path@, path.len() - ".scribe.cs".spec_bytes().len(), ".scribe.cs".spec_bytes())),
{
    let suffix = ".scribe.cs".as_bytes();
    mentions_target || path.len() < suffix.len()
        || !matches_at(path, path.len() - suffix.len(), suffix)
}

/// EnableDefaultCompileItems uses an ordinal case-insensitive comparison.
pub fn disabled(value: &[u8]) -> (off: bool)
    ensures off == (value.len() == "false".spec_bytes().len() == "FALSE".spec_bytes().len()
        && forall|i:int| 0 <= i < value.len() ==> (#[trigger] value@[i] == "false".spec_bytes()[i]
            || value@[i] == "FALSE".spec_bytes()[i])),
{
    let lower = "false".as_bytes();
    let upper = "FALSE".as_bytes();
    proof {
        reveal_strlit("false");
        reveal_strlit("FALSE");
        vstd::string::is_ascii_spec_bytes("false");
        vstd::string::is_ascii_spec_bytes("FALSE");
    }
    if value.len() != lower.len() { return false; }
    let mut i = 0;
    while i < value.len()
        invariant
            i <= value.len(), value.len() == lower.len() == upper.len(),
            lower@ == "false".spec_bytes(), upper@ == "FALSE".spec_bytes(),
            forall|j:int| 0 <= j < i ==> (#[trigger] value@[j] == lower@[j] || value@[j] == upper@[j]),
        decreases value.len() - i,
    {
        if value[i] != lower[i] && value[i] != upper[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub open spec fn at(text: Seq<u8>, start: int, word: Seq<u8>) -> bool {
    0 <= start && start + word.len() <= text.len()
        && text.subrange(start, start + word.len()) == word
}

fn matches_at(text: &[u8], start: usize, word: &[u8]) -> (hit: bool)
    ensures hit == at(text@, start as int, word@),
{
    if start > text.len() || word.len() > text.len() - start { return false; }
    let mut i = 0;
    while i < word.len()
        invariant
            i <= word.len(), start + word.len() <= text.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] word@[j] == text@[start+j],
        decreases word.len() - i,
    {
        if text[start+i] != word[i] {
            assert(text@.subrange(start as int, start + word.len())[i as int] != word@[i as int]);
            return false;
        }
        i += 1;
    }
    assert(text@.subrange(start as int, start + word.len()) =~= word@);
    true
}

fn exactly(text: &[u8], word: &[u8]) -> (hit: bool)
    ensures hit == (text@ == word@),
{
    assert(text@.subrange(0, text.len() as int) =~= text@);
    word.len() == text.len() && matches_at(text, 0, word)
}

pub fn production(path: &[u8]) -> (take: bool)
    ensures take == (at(path@, 0, "tools/".spec_bytes())
        && !at(path@, 0, "tools/tests/".spec_bytes())
        && at(path@, path.len() - ".csproj".spec_bytes().len(), ".csproj".spec_bytes())),
{
    let ext = ".csproj".as_bytes();
    path.len() >= ext.len() && matches_at(path, 0, "tools/".as_bytes())
        && !matches_at(path, 0, "tools/tests/".as_bytes())
        && matches_at(path, path.len() - ext.len(), ext)
}

pub open spec fn hit(parts: Seq<Part>, units: Seq<u16>) -> bool {
    prefixes(parts, units, parts.len() as int)[units.len() as int]
}

pub fn included(defaults: bool, path: &[u8], directory: &[u8],
                patterns: &[Vec<Part>], units: &[u16]) -> (take: bool)
    requires units.len() < usize::MAX,
    ensures take == ((defaults && at(path@, 0, directory@))
        || exists|i:int| 0 <= i < patterns.len() && hit(#[trigger] patterns@[i]@, units@)),
{
    if defaults && matches_at(path, 0, directory) { return true; }
    let mut i = 0;
    while i < patterns.len()
        invariant
            units.len() < usize::MAX,
            i <= patterns.len(),
            forall|j:int| 0 <= j < i ==> !hit(#[trigger] patterns@[j]@, units@),
        decreases patterns.len() - i,
    {
        if matches_path(&patterns[i], units) {
            assert(hit(patterns@[i as int]@, units@));
            return true;
        }
        i += 1;
    }
    false
}

/// LoadOptions.None drops ordinary all-XML-whitespace runs unless xml:space
/// is preserve. A CDATA section is always significant, even between comments.
pub fn keep_text(bytes: &[u8], preserve: bool, cdata: bool) -> (keep: bool)
    ensures keep == (preserve || cdata || exists|i:int| 0 <= i < bytes.len()
        && !xml_space(#[trigger] bytes@[i])),
{
    if preserve || cdata { return true; }
    let mut i = 0;
    while i < bytes.len()
        invariant
            i <= bytes.len(),
            forall|k:int| 0 <= k < i ==> xml_space(#[trigger] bytes@[k]),
        decreases bytes.len() - i,
    {
        let b = bytes[i];
        if b != 9 && b != 10 && b != 13 && b != 32 { return true; }
        i += 1;
    }
    false
}

pub open spec fn xml_space(b: u8) -> bool {
    b == 9 || b == 10 || b == 13 || b == 32
}

pub fn executable(value: &[u8]) -> (take: bool)
    ensures take == (value@ == "Exe".spec_bytes() || value@ == "WinExe".spec_bytes()),
{
    exactly(value, "Exe".as_bytes()) || exactly(value, "WinExe".as_bytes())
}

pub fn entry(name: &[u8], is_static: bool) -> (take: bool)
    ensures take == (name@ == "Main".spec_bytes() && is_static),
{
    is_static && exactly(name, "Main".as_bytes())
}

/// Binding a reference to a missing project can fail. When the first
/// executable owns no source, its empty entry set is already conclusive.
pub fn first_has_source(owners: &[&[usize]]) -> (found: bool)
    ensures found == (exists|i:int| 0 <= i < owners.len() &&
        (#[trigger] owners@[i])@.contains(0usize)),
{
    let mut i = 0;
    while i < owners.len()
        invariant
            i <= owners.len(),
            forall|k:int| 0 <= k < i ==> !(#[trigger] owners@[k])@.contains(0usize),
        decreases owners.len() - i,
    {
        let row = owners[i];
        let mut j = 0;
        while j < row.len()
            invariant
                i < owners.len(), row == owners@[i as int], j <= row.len(),
                forall|k:int| 0 <= k < j ==> #[trigger] row@[k] != 0,
            decreases row.len() - j,
        {
            if row[j] == 0 {
                assert(row@.contains(0usize));
                assert(owners@[i as int]@.contains(0usize));
                return true;
            }
            j += 1;
        }
        assert(!row@.contains(0usize));
        i += 1;
    }
    false
}

/// Input order here is executable project order after ordinal sorting.
pub fn first_missing(counts: &[(usize, usize)]) -> (failure: Option<usize>)
    ensures
        match failure {
            Some(i) => i < counts.len() && counts@[i as int] == (0usize, 0usize)
                && forall|j:int| 0 <= j < i ==> #[trigger] counts@[j] != (0usize, 0usize),
            None => forall|j:int| 0 <= j < counts.len() ==> #[trigger] counts@[j] != (0usize, 0usize),
        },
{
    let mut i = 0;
    while i < counts.len()
        invariant
            i <= counts.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] counts@[j] != (0usize, 0usize),
        decreases counts.len() - i,
    {
        let (methods, globals) = counts[i];
        if methods == 0 && globals == 0 {
            return Some(i);
        }
        i += 1;
    }
    None
}
#[derive(Clone, Copy)]
pub enum Part {
    Literal(u16),
    One,
    Star,
    Deep,
    Directories,
}

// A column k denotes the path prefix of length k. Deep can consume a slash,
// but cannot consume LF. A segment wildcard has the opposite restrictions.
pub open spec fn span(before: Seq<bool>, path: Seq<u16>, k: int, deep: bool) -> bool
    recommends 0 <= k <= path.len(), before.len() == path.len() + 1,
    decreases k,
{
    before[k] || (k > 0
        && (if deep { path[k - 1] != 10 } else { path[k - 1] != 47 })
        && span(before, path, k - 1, deep))
}

pub open spec fn accepts(part: Part, before: Seq<bool>, path: Seq<u16>, k: int) -> bool
    recommends 0 <= k <= path.len(), before.len() == path.len() + 1,
{
    match part {
        Part::Literal(c) => k > 0 && before[k-1] && path[k-1] == c,
        Part::One => k > 0 && before[k-1] && path[k-1] != 47,
        Part::Star => span(before, path, k, false),
        Part::Deep => span(before, path, k, true),
        Part::Directories => before[k] ||
            (k > 0 && path[k-1] == 47 && span(before, path, k-1, true)),
    }
}

/// Advance all prefixes at once. No recursive search or regex backtracking.
pub fn advance(part: Part, path: &[u16], before: &[bool], mut after: Vec<bool>) -> (row: Vec<bool>)
    requires
        before.len() == path.len() + 1,
        after.len() == before.len(),
    ensures
        row.len() == before.len(),
        forall|k:int| 0 <= k < before.len() ==>
            #[trigger] row@[k] == accepts(part, before@, path@, k),
{
    after[0] = match part {
        Part::Literal(_) | Part::One => false,
        _ => before[0],
    };
    let mut deep = before[0];
    let mut i = 0;
    while i < path.len()
        invariant
            i <= path.len(),
            before.len() == path.len() + 1,
            after.len() == before.len(),
            deep == span(before@, path@, i as int, true),
            forall|k:int| 0 <= k <= i ==>
                #[trigger] after@[k] == accepts(part, before@, path@, k),
        decreases path.len() - i,
    {
        let c = path[i];
        let next = before[i+1] || (deep && c != 10);
        let hit = match part {
            Part::Literal(unit) => before[i] && c == unit,
            Part::One => before[i] && c != 47,
            Part::Star => before[i+1] || (after[i] && c != 47),
            Part::Deep => next,
            Part::Directories => before[i+1] || (deep && c == 47),
        };
        assert(hit == accepts(part, before@, path@, i as int + 1));
        after[i+1] = hit;
        deep = next;
        i += 1;
    }
    after
}

pub open spec fn prefixes(parts: Seq<Part>, path: Seq<u16>, n: int) -> Seq<bool>
    recommends 0 <= n <= parts.len(),
    decreases n,
{
    if n <= 0 {
        Seq::new(path.len() + 1, |k:int| k == 0)
    } else {
        let row = prefixes(parts, path, n-1);
        Seq::new(path.len() + 1, |k:int| accepts(parts[n-1], row, path, k))
    }
}

pub fn matches_path(parts: &[Part], path: &[u16]) -> (hit: bool)
    requires path.len() < usize::MAX,
    ensures hit == prefixes(parts@, path@, parts.len() as int)[path.len() as int],
{
    let mut row = vec![false; path.len() + 1];
    let mut scratch = vec![false; path.len() + 1];
    row[0] = true;
    assert(row@ =~= prefixes(parts@, path@, 0));
    let mut i = 0;
    while i < parts.len()
        invariant
            i <= parts.len(),
            path.len() < usize::MAX,
            row.len() == path.len() + 1, scratch.len() == path.len() + 1,
            row@ == prefixes(parts@, path@, i as int),
        decreases parts.len() - i,
    {
        scratch = advance(parts[i], path, &row, scratch);
        assert(scratch@ =~= prefixes(parts@, path@, i as int + 1));
        std::mem::swap(&mut row, &mut scratch);
        i += 1;
    }
    row[path.len()]
}

// Greedy token boundaries of GlobRegex. Only an immediately following slash
// turns ** into the optional directory prefix.
pub open spec fn segment(pattern: Seq<u16>, i: int) -> (Part, int)
    recommends 0 <= i < pattern.len(),
{
    if pattern[i] == 42 {
        if i + 1 < pattern.len() && pattern[i + 1] == 42 {
            if i + 2 < pattern.len() && pattern[i + 2] == 47 {
                (Part::Directories, i + 3)
            } else {
                (Part::Deep, i + 2)
            }
        } else {
            (Part::Star, i + 1)
        }
    } else if pattern[i] == 63 {
        (Part::One, i + 1)
    } else {
        (Part::Literal(pattern[i]), i + 1)
    }
}

pub open spec fn parsed(pattern: Seq<u16>, parts: Seq<Part>, end: int) -> bool
    decreases parts.len(),
{
    if parts.len() == 0 {
        end == 0
    } else {
        exists|start: int| 0 <= start < end <= pattern.len()
            && #[trigger] segment(pattern, start) == (parts.last(), end)
            && parsed(pattern, parts.drop_last(), start)
    }
}

pub fn tokenize(pattern: &[u16]) -> (parts: Vec<Part>)
    ensures parsed(pattern@, parts@, pattern.len() as int),
{
    let mut parts = Vec::new();
    let mut i = 0;
    while i < pattern.len()
        invariant i <= pattern.len(), parsed(pattern@, parts@, i as int),
        decreases pattern.len() - i,
    {
        let ghost start = i as int;
        let unit = pattern[i];
        i += 1;
        let part = if unit == 42 {
            if i < pattern.len() && pattern[i] == 42 {
                i += 1;
                if i < pattern.len() && pattern[i] == 47 {
                    i += 1;
                    Part::Directories
                } else {
                    Part::Deep
                }
            } else {
                Part::Star
            }
        } else if unit == 63 {
            Part::One
        } else {
            Part::Literal(unit)
        };
        let ghost prior = parts@;
        parts.push(part);
        assert(parts@.drop_last() =~= prior);
        assert(segment(pattern@, start) == (parts@.last(), i as int));
        assert(parsed(pattern@, parts@, i as int));
    }
    parts
}

/// A parent can cancel a previous component, never the repository root.
pub open spec fn reduce<'a>(stack: Seq<&'a str>, segment: &'a str) -> Option<Seq<&'a str>> {
    if segment.spec_bytes().len() == 0 || segment.spec_bytes() == ".".spec_bytes() {
        Some(stack)
    } else if segment.spec_bytes() == "..".spec_bytes() {
        if stack.len() > 0 { Some(stack.drop_last()) } else { None }
    } else {
        Some(stack.push(segment))
    }
}

pub open spec fn normalize<'a>(parts: Seq<&'a str>, n: int) -> Option<Seq<&'a str>>
    recommends 0 <= n <= parts.len(),
    decreases n,
{
    if n <= 0 {
        Some(Seq::empty())
    } else {
        match normalize(parts, n - 1) {
            None => None,
            Some(stack) => reduce(stack, parts[n-1]),
        }
    }
}

proof fn escaped(parts: Seq<&str>, n: int)
    requires 0 <= n <= parts.len(), normalize(parts, n).is_none(),
    ensures normalize(parts, parts.len() as int).is_none(),
    decreases parts.len() - n,
{
    if n < parts.len() {
        escaped(parts, n + 1);
    }
}

pub fn components<'a>(parts: &[&'a str]) -> (result: Option<Vec<&'a str>>)
    ensures match result {
        Some(v) => normalize(parts@, parts.len() as int) == Some(v@),
        None => normalize(parts@, parts.len() as int).is_none(),
    },
{
    let mut stack = Vec::new();
    let mut i = 0;
    while i < parts.len()
        invariant i <= parts.len(), normalize(parts@, i as int) == Some(stack@),
        decreases parts.len() - i,
    {
        let segment = parts[i];
        let bytes = segment.as_bytes();
        if !bytes.is_empty() && !exactly(bytes, ".".as_bytes()) {
            if exactly(bytes, "..".as_bytes()) {
                if stack.pop().is_none() {
                    proof { escaped(parts@, i as int + 1); }
                    return None;
                }
            } else {
                stack.push(segment);
            }
        }
        i += 1;
    }
    Some(stack)
}
} // verus!
