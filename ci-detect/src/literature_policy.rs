#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::bootstrap::matches;
#[cfg(verus_keep_ghost)]
use super::{bootstrap::occurs, duplicate::digit};

verus! {

// CLR '$' also matches immediately before one final LF. Keep the original
// string (including that LF) for ordinal ID insertion and TASK membership.
pub open spec fn end(s: Seq<u16>) -> int {
    if s.len() > 0 && s.last() == 10 { s.len() - 1 } else { s.len() as int }
}

fn limit(s: &[u16]) -> (n: usize)
    ensures n == end(s@), n <= s.len(),
{
    if !s.is_empty() && s[s.len() - 1] == 10 { s.len() - 1 } else { s.len() }
}

pub open spec fn four(s: Seq<u16>, i: int) -> bool {
    0 <= i && i + 4 <= s.len() && digit(s[i]) && digit(s[i + 1])
        && digit(s[i + 2]) && digit(s[i + 3])
}

fn digits(s: &[u16], i: usize) -> (ok: bool)
    requires i + 4 <= s.len(),
    ensures ok == four(s@, i as int),
{
    matches!(s[i], 48..=57) && matches!(s[i + 1], 48..=57)
        && matches!(s[i + 2], 48..=57) && matches!(s[i + 3], 48..=57)
}

pub fn code(s: &[u16], query: bool) -> (ok: bool)
    ensures ok == (end(s@) == 8 && s@[0] == 68 && s@[1] == 53 && s@[2] == 45
        && s@[3] == (if query { 81u16 } else { 84u16 }) && four(s@, 4)),
{
    limit(s) == 8 && s[0] == 68 && s[1] == 53 && s[2] == 45
        && s[3] == (if query { 81 } else { 84 }) && digits(s, 4)
}

pub open spec fn separator() -> Seq<u16> { seq![45u16, 45] }

pub fn needs_tag(s: &[u16]) -> (missing: bool)
    ensures missing == (occurs(s@, seq![68u16, 53, 47, 69, 47], false, 0)
        && !(exists|i: int| #[trigger] occurs(s@, separator(), false, i))),
{
    let tag = [45u16, 45];
    assert(tag@ == separator());
    matches(s, &[68u16, 53, 47, 69, 47], 1, false) && !matches(s, &tag, 3, false)
}

// The optional version has at least one ASCII digit and no upper bound.
pub open spec fn version(s: Seq<u16>, i: int, n: int) -> bool {
    i == n || (0 <= i && i + 1 < n <= s.len() && (s[i] == 86 || s[i] == 118)
        && forall|j: int| i < j < n ==> digit(#[trigger] s[j]))
}

fn version_at(s: &[u16], i: usize, n: usize) -> (ok: bool)
    requires i <= n <= s.len(),
    ensures ok == version(s@, i as int, n as int),
{
    if i == n { return true; }
    if i + 1 == n || !matches!(s[i], 86 | 118) { return false; }
    let mut j = i + 1;
    while j < n
        invariant
            i + 1 < n <= s.len(), i < j <= n,
            forall|k: int| i < k < j ==> digit(#[trigger] s@[k]),
        decreases n - j,
    {
        if !matches!(s[j], 48..=57) {
            assert(!digit(s@[j as int]));
            return false;
        }
        j += 1;
    }
    true
}

pub open spec fn article(s: Seq<u16>, i: int, n: int) -> bool {
    0 <= i && i + 9 <= n <= s.len() && four(s, i) && s[i + 4] == 46 && four(s, i + 5)
        && version(s, if i + 9 < n && digit(s[i + 9]) { i + 10 } else { i + 9 }, n)
}

pub fn arxiv(s: &[u16]) -> (ok: bool)
    ensures ok == article(s@, if occurs(s@, seq![97u16, 114, 88, 105, 118, 58], true, 0)
        { 6 } else { 0 }, end(s@)),
{
    let i = if matches(s, &[97u16, 114, 88, 105, 118, 58], 1, true) { 6usize } else { 0 };
    let n = limit(s);
    if i + 9 > n || !digits(s, i) || s[i + 4] != 46 || !digits(s, i + 5) { return false; }
    let fifth = i + 9 < n && matches!(s[i + 9], 48..=57);
    version_at(s, if fifth { i + 10 } else { i + 9 }, n)
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Document, Parse, Queries, Tasks, Next, Id, Target, Gid, Source, Path, SourceFile,
    Pending, Known, TargetFile, Doi, Arxiv,
    MissingDocument, ParseError, MissingList, MissingId, BadId, MissingGid, NeedsTag,
    InvalidGid, InvalidPath, MissingSource, Unresolved, MissingTarget, NoIdentifier, Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer { Absent, No, Yes, Untagged }

// A lookup must use this row's successful parse, never a preceding row's GID.
pub fn parsed_target(step: Step, answer: Answer, previous: bool) -> (parsed: bool)
    ensures
        step == Step::Next ==> !parsed,
        step == Step::Gid ==> (parsed == (answer == Answer::Yes)),
        step != Step::Next && step != Step::Gid ==> parsed == previous,
{
    match step {
        Step::Next => false,
        Step::Gid => matches!(answer, Answer::Yes),
        _ => previous,
    }
}

// Emission is synchronous. No query is advanced until its last diagnostic
// has been accepted; only a missing/non-string ID skips the row outright.
pub fn advance(step: Step, answer: Answer, parsed: bool) -> (next: Step)
    ensures
        step == Step::Document ==> next == (if answer == Answer::Yes { Step::Parse } else { Step::MissingDocument }),
        step == Step::Parse ==> next == (if answer == Answer::Yes { Step::Queries } else { Step::ParseError }),
        step == Step::Queries ==> next == (if answer == Answer::Yes { Step::Tasks } else { Step::MissingList }),
        step == Step::Tasks ==> next == Step::Next,
        step == Step::Next ==> next == (if answer == Answer::Yes { Step::Id } else { Step::Done }),
        step == Step::Id ==> next == (if answer == Answer::Absent { Step::MissingId }
            else if answer == Answer::Yes { Step::Target } else { Step::BadId }),
        step == Step::BadId ==> next == Step::Target,
        step == Step::Target ==> next == (if answer == Answer::Yes { Step::Gid } else { Step::MissingGid }),
        step == Step::Gid ==> next == (if answer == Answer::Yes { Step::Source }
            else if answer == Answer::Untagged { Step::NeedsTag } else { Step::InvalidGid }),
        step == Step::MissingGid || step == Step::NeedsTag || step == Step::InvalidGid ==> next == Step::Source,
        step == Step::Source ==> next == (if answer == Answer::Yes { Step::Path } else { Step::Pending }),
        step == Step::Path ==> next == (if answer == Answer::Yes { Step::SourceFile } else { Step::InvalidPath }),
        step == Step::SourceFile ==> next == (if answer == Answer::Yes { Step::Pending } else { Step::MissingSource }),
        step == Step::InvalidPath || step == Step::MissingSource ==> next == Step::Pending,
        step == Step::Pending ==> next == (if answer == Answer::Absent {
            if parsed { Step::TargetFile } else { Step::Doi }
        } else if answer == Answer::Yes { Step::Known } else { Step::Unresolved }),
        step == Step::Known ==> next == (if answer == Answer::Yes { Step::Next } else { Step::Unresolved }),
        step == Step::TargetFile ==> next == (if answer == Answer::Yes { Step::Doi } else { Step::MissingTarget }),
        step == Step::MissingTarget ==> next == Step::Doi,
        step == Step::Doi ==> next == (if answer == Answer::Yes { Step::Next } else { Step::Arxiv }),
        step == Step::Arxiv ==> next == (if answer == Answer::Yes { Step::Next } else { Step::NoIdentifier }),
        step == Step::MissingId || step == Step::Unresolved || step == Step::NoIdentifier ==> next == Step::Next,
        step == Step::MissingDocument || step == Step::ParseError || step == Step::MissingList ==> next == Step::Done,
{
    let yes = matches!(answer, Answer::Yes);
    match step {
        Step::Document => if yes { Step::Parse } else { Step::MissingDocument },
        Step::Parse => if yes { Step::Queries } else { Step::ParseError },
        Step::Queries => if yes { Step::Tasks } else { Step::MissingList },
        Step::Next => if yes { Step::Id } else { Step::Done },
        Step::Id => if matches!(answer, Answer::Absent) { Step::MissingId }
            else if yes { Step::Target } else { Step::BadId },
        Step::BadId => Step::Target,
        Step::Target => if yes { Step::Gid } else { Step::MissingGid },
        Step::Gid => if yes { Step::Source }
            else if matches!(answer, Answer::Untagged) { Step::NeedsTag } else { Step::InvalidGid },
        Step::MissingGid | Step::NeedsTag | Step::InvalidGid => Step::Source,
        Step::Source => if yes { Step::Path } else { Step::Pending },
        Step::Path => if yes { Step::SourceFile } else { Step::InvalidPath },
        Step::SourceFile => if yes { Step::Pending } else { Step::MissingSource },
        Step::InvalidPath | Step::MissingSource => Step::Pending,
        Step::Pending => if !matches!(answer, Answer::Absent) {
            if yes { Step::Known } else { Step::Unresolved }
        } else if parsed { Step::TargetFile } else { Step::Doi },
        Step::Known => if yes { Step::Next } else { Step::Unresolved },
        Step::TargetFile => if yes { Step::Doi } else { Step::MissingTarget },
        Step::MissingTarget => Step::Doi,
        Step::Doi => if yes { Step::Next } else { Step::Arxiv },
        Step::Arxiv => if yes { Step::Next } else { Step::NoIdentifier },
        Step::Tasks | Step::MissingId | Step::Unresolved | Step::NoIdentifier => Step::Next,
        Step::MissingDocument | Step::ParseError | Step::MissingList | Step::Done => Step::Done,
    }
}

} // verus!
