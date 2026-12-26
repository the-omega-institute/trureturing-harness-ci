#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn valid_size(n: usize) -> (ok: bool)
    ensures ok == (0 < n <= i32::MAX)
{
    n != 0 && n <= i32::MAX as usize
}

pub fn can_execute(poisoned: bool, recorded: usize, selected: usize) -> (ok: bool)
    ensures ok == (!poisoned && recorded < selected && 0 < selected <= i32::MAX)
{
    !poisoned && recorded < selected && valid_size(selected)
}

pub fn complete(poisoned: bool, recorded: usize, selected: usize) -> (ok: bool)
    ensures ok == (!poisoned && recorded == selected && 0 < selected <= i32::MAX)
{
    !poisoned && recorded == selected && valid_size(selected)
}

pub fn ordered(previous: u128, start: u128, end: u128) -> (ok: bool)
    ensures ok == (previous <= start <= end)
{
    previous <= start && start <= end
}

pub fn fresh(previous: &[u128], id: u128) -> (ok: bool)
    ensures ok == (id != 0 && forall|i:int| 0 <= i < previous.len() ==> previous@[i] != id)
{
    if id == 0 { return false; }
    let mut i = 0;
    while i < previous.len()
        invariant
            i <= previous.len(),
            forall|k:int| 0 <= k < i ==> previous@[k] != id,
        decreases previous.len() - i,
    {
        if previous[i] == id { return false; }
        i += 1;
    }
    true
}

pub open spec fn initial(b: u8) -> bool {
    b == 95 || 65 <= b <= 90 || 97 <= b <= 122
}

pub open spec fn valid_at(s: Seq<u8>, i: int, qualified: bool) -> bool
    recommends 0 <= i < s.len()
{
    initial(s[i]) || (i > 0 && s[i-1] != 46 &&
        (48 <= s[i] <= 57 || (qualified && s[i] == 46 && i + 1 < s.len())))
}

// Assembly stems and class names use dots between identifier segments.
// Method names have one segment. Theory arguments belong to the display name.
pub fn identifier(s: &[u8], qualified: bool) -> (ok: bool)
    ensures ok == (s.len() > 0 && forall|i:int| 0 <= i < s.len() ==> valid_at(s@, i, qualified))
{
    if s.is_empty() { return false; }
    let mut i = 0;
    while i < s.len()
        invariant
            i <= s.len(),
            forall|k:int| 0 <= k < i ==> valid_at(s@, k, qualified),
        decreases s.len() - i,
    {
        let b = s[i];
        let first = b == 95 || (65..=90).contains(&b) || (97..=122).contains(&b);
        let later = i > 0 && s[i-1] != 46;
        if !(first || (later && ((48..=57).contains(&b)
            || (qualified && b == 46 && i + 1 < s.len())))) {
            assert(!valid_at(s@, i as int, qualified));
            return false;
        }
        assert(valid_at(s@, i as int, qualified));
        i += 1;
    }
    true
}

pub fn display(name: &[u8], full_method: &[u8]) -> (ok: bool)
    ensures ok == (name.len() >= full_method.len()
        && name@.take(full_method.len() as int) == full_method@
        && (name.len() == full_method.len() || (
            name.len() - full_method.len() >= 2
            && name@[full_method.len() as int] == 40 && name@.last() == 41)))
{
    if name.len() < full_method.len() { return false; }
    let mut i = 0;
    while i < full_method.len()
        invariant
            full_method.len() <= name.len(), i <= full_method.len(),
            forall|k:int| 0 <= k < i ==> name@[k] == full_method@[k],
        decreases full_method.len() - i,
    {
        if name[i] != full_method[i] {
            assert(name@.take(full_method.len() as int)[i as int] != full_method@[i as int]);
            return false;
        }
        i += 1;
    }
    assert(name@.take(full_method.len() as int) =~= full_method@);
    name.len() == i || (name.len() - i >= 2 && name[i] == 40 && name[name.len()-1] == 41)
}

pub fn xml_char(c: u32) -> (ok: bool)
    ensures ok == (c == 9 || c == 10 || c == 13 || 32 <= c <= 0xd7ff ||
        0xe000 <= c <= 0xfffd || 0x10000 <= c <= 0x10ffff)
{
    c == 9 || c == 10 || c == 13 || (32..=0xd7ff).contains(&c) ||
        (0xe000..=0xfffd).contains(&c) || (0x10000..=0x10ffff).contains(&c)
}

// XML forbids some BMP units even in numeric references. Emit these as
// literal escapes, leaving TAB, LF and CR for XML whitespace handling.
pub fn diagnostic_unit(c: u32) -> (unit: Option<u16>)
    ensures
        unit.is_some() == ((c < 32 && c != 9 && c != 10 && c != 13) ||
            0xd800 <= c <= 0xdfff || c == 0xfffe || c == 0xffff),
        match unit { Some(value) => value == c, None => true },
{
    if c <= 0xffff && !xml_char(c) { Some(c as u16) } else { None }
}

// TRX diagnostic text represents each supplementary scalar by its two
// escaped UTF-16 code units. The two ranges and reconstruction fix the pair.
pub fn diagnostic_pair(c: u32) -> (pair: Option<(u16, u16)>)
    ensures
        pair.is_some() == (0x10000 <= c <= 0x10ffff),
        match pair {
            Some((hi, lo)) => 0xd800 <= hi <= 0xdbff && 0xdc00 <= lo <= 0xdfff &&
                c == 0x10000 + (hi - 0xd800) * 1024 + (lo - 0xdc00),
            None => true,
        },
{
    if !(0x10000..=0x10ffff).contains(&c) { return None; }
    let offset = c - 0x10000;
    let high = 0xd800 + offset / 1024;
    let low = 0xdc00 + offset % 1024;
    Some((high as u16, low as u16))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Passed, Failed, Error }

#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub error: usize,
}

impl Summary {
    pub fn is_success(&self) -> (ok: bool)
        ensures ok == (0 < self.total <= i32::MAX && self.total == self.passed
            && self.failed == 0 && self.error == 0)
    {
        valid_size(self.total) && self.total == self.passed && self.failed == 0 && self.error == 0
    }

    pub(crate) fn label(&self) -> (label: &'static str)
        ensures
            (label@ == "Completed"@) == (0 < self.total <= i32::MAX &&
                self.total == self.passed && self.failed == 0 && self.error == 0),
            label@ == "Completed"@ || label@ == "Failed"@,
    {
        if self.is_success() { "Completed" } else {
            assert("Failed"@ != "Completed"@) by {
                reveal_strlit("Failed");
                reveal_strlit("Completed");
                assert("Failed"@.len() == 6);
                assert("Completed"@.len() == 9);
            }
            "Failed"
        }
    }
}

pub open spec fn occurrences(rows: Seq<State>, target: State) -> nat
    decreases rows.len()
{
    if rows.len() == 0 { 0 } else {
        occurrences(rows.drop_last(), target) + if rows.last() == target { 1nat } else { 0nat }
    }
}

pub fn summarize(rows: &[State]) -> (s: Summary)
    ensures
        s.total == rows.len(),
        s.total == s.passed + s.failed + s.error,
        s.passed == occurrences(rows@, State::Passed),
        s.failed == occurrences(rows@, State::Failed),
        s.error == occurrences(rows@, State::Error),
        (s.total == s.passed) == (forall|k:int| 0 <= k < rows.len() ==> rows@[k] == State::Passed),
{
    let mut i = 0;
    let mut passed: usize = 0;
    let mut failed: usize = 0;
    let mut error: usize = 0;
    while i < rows.len()
        invariant
            i <= rows.len(),
            i == passed + failed + error,
            passed == occurrences(rows@.take(i as int), State::Passed),
            failed == occurrences(rows@.take(i as int), State::Failed),
            error == occurrences(rows@.take(i as int), State::Error),
            (i == passed) == (forall|k:int| 0 <= k < i ==> rows@[k] == State::Passed),
        decreases rows.len() - i,
    {
        proof {
            let prefix = rows@.take(i+1);
            assert(prefix.drop_last() =~= rows@.take(i as int));
            assert(prefix.last() == rows@[i as int]);
        }
        match rows[i] {
            State::Passed => passed += 1,
            State::Failed => failed += 1,
            State::Error => error += 1,
        }
        i += 1;
    }
    assert(rows@.take(rows.len() as int) =~= rows@);
    Summary {total: i, passed, failed, error}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
    ArgumentOutOfRange,
    UnsupportedSyntax,
    DecoderFallback,
    /// An ordinary xUnit fact or theory threw Xunit.SkipException. Supply its raw reason.
    SkipException,
    /// A failed Assert.True with an explicit, non-null string argument.
    AssertTrueWithMessage,
    /// Complete adapter message, including System.ComponentModel.Win32Exception.
    Win32Exception,
    /// Complete adapter message, including System.TimeoutException.
    TimeoutException,
    Argument,
    DirectoryNotFound,
    FileNotFound,
    UnauthorizedAccess,
    Io,
    InvalidData,
    Json,
    KeyNotFound,
}

#[derive(Debug)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
    Error { message: String },
}

impl Outcome {
    /// Preserve VSTest element spelling for explicit assertions and typed exceptions.
    pub(crate) fn vstest_text(&self) -> (exact: bool)
        ensures exact == match self {
            Outcome::Failed { kind, .. } => kind is AssertTrueWithMessage
                || kind is Win32Exception || kind is TimeoutException
                || kind is Argument || kind is DirectoryNotFound || kind is FileNotFound
                || kind is UnauthorizedAccess || kind is Io || kind is InvalidData
                || kind is Json || kind is KeyNotFound,
            _ => false,
        },
    {
        matches!(self, Outcome::Failed {
            kind: FailureKind::AssertTrueWithMessage | FailureKind::Win32Exception
                | FailureKind::TimeoutException | FailureKind::Argument
                | FailureKind::DirectoryNotFound | FailureKind::FileNotFound
                | FailureKind::UnauthorizedAccess | FailureKind::Io | FailureKind::InvalidData
                | FailureKind::Json | FailureKind::KeyNotFound, ..
        })
    }

    pub(crate) fn explicit_assert_true(&self) -> (explicit: bool)
        ensures explicit == (self matches Outcome::Failed {
            kind: FailureKind::AssertTrueWithMessage, ..
        }),
    {
        matches!(self, Outcome::Failed { kind: FailureKind::AssertTrueWithMessage, .. })
    }

    /// The caller computes blank using Rust's Unicode whitespace rules.
    pub(crate) fn accepts_message(&self, blank: bool) -> (ok: bool)
        ensures ok == (!blank || (self matches Outcome::Failed {
            kind: FailureKind::AssertTrueWithMessage, ..
        })),
    {
        !blank || self.explicit_assert_true()
    }

    /// An explicitly empty string has no Message element. Whitespace is data.
    pub(crate) fn message(&self) -> (text: Option<&str>)
        ensures
            match self {
                Outcome::Passed => text.is_none(),
                Outcome::Failed { kind, message } => {
                    &&& text.is_none() == (kind is AssertTrueWithMessage && message@.len() == 0)
                    &&& match text { Some(s) => s@ == message@, None => true }
                },
                Outcome::Error { message } =>
                    match text { Some(s) => s@ == message@, None => false },
            },
    {
        match self {
            Outcome::Passed => None,
            Outcome::Failed { message, .. } | Outcome::Error { message } => {
                if self.explicit_assert_true() && message.as_str().is_empty() {
                    None
                } else {
                    Some(message.as_str())
                }
            }
        }
    }

    /// The adapter includes the exception type for an unhandled skip.
    pub(crate) fn message_prefix(&self) -> (prefix: &'static str)
        ensures
            match self {
                Outcome::Failed { kind: FailureKind::SkipException, .. } =>
                    prefix@ == "Xunit.SkipException : "@,
                _ => prefix@ == ""@,
            },
    {
        match self {
            Outcome::Failed { kind: FailureKind::SkipException, .. } => "Xunit.SkipException : ",
            _ => "",
        }
    }

    pub fn state(&self) -> (s: State)
        ensures
            (s is Passed) == (self is Passed),
            (s is Failed) == (self is Failed),
            (s is Error) == (self is Error),
    {
        match self {
            Outcome::Passed => State::Passed,
            Outcome::Failed { .. } => State::Failed,
            Outcome::Error { .. } => State::Error,
        }
    }
}

impl State {
    pub fn label(self) -> (label: &'static str)
        ensures
            (self is Passed) ==> (label@ == "Passed"@),
            (self is Failed) ==> (label@ == "Failed"@),
            (self is Error) ==> (label@ == "Error"@),
    {
        match self {
            State::Passed => "Passed",
            State::Failed => "Failed",
            State::Error => "Error",
        }
    }
}
}
