//! Same decision functions for ordinary Rust and the standalone Verus check.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case { Checkout, Untracked, Staged, Unstaged, Committed }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Checkout, Init, Base, WriteClean, AddClean, CommitClean, ScanClean,
    WriteViolation, AddViolation, CommitViolation, ScanViolation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next { Run(Step), Pass, CheckoutFailure, WrongExit(i32), MissingWitness }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    Assertion,
    AssertTrueWithMessage,
    InvalidOperation,
}

#[derive(Debug, Eq, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone))]
pub enum Outcome {
    Passed,
    Failed {
        kind: FailureKind,
        message: String,
    },
    LaunchFailed {
        message: String,
    },
    Error {
        message: String,
    },
    /// The managed timeout guard raises SkipException. Keep this distinct
    /// from a pass, an assertion and a failed process launch.
    Skipped {
        message: String,
    },
}

pub fn interrupted() -> (result: Outcome)
    ensures result is Error,
{
    Outcome::Error { message: "Git operation interrupted".to_string() }
}

// A signal observed during cleanup vetoes success, preserving any earlier failure.
pub fn finish(prior: Outcome, signal: usize) -> (result: Outcome)
    ensures
        result is Passed <==> prior is Passed && signal == 0,
        prior is Passed && signal != 0 ==> result is Error,
        !(prior is Passed) || signal == 0 ==> result == prior,
{
    match prior {
        Outcome::Passed if signal != 0 => interrupted(),
        _ => prior,
    }
}

pub fn assertion(decision: Next, message: String) -> (result: Outcome)
    ensures
        match result {
            Outcome::Failed { kind, message: text } =>
                text@ == message@ && kind == if decision is CheckoutFailure {
                    FailureKind::AssertTrueWithMessage
                } else { FailureKind::Assertion },
            _ => false,
        },
{
    let kind = match decision {
        Next::CheckoutFailure => FailureKind::AssertTrueWithMessage,
        _ => FailureKind::Assertion,
    };
    Outcome::Failed { kind, message }
}

pub fn launch_failure(native: bool, message: String) -> (result: Outcome)
    ensures
        match result {
            Outcome::LaunchFailed { message: text } => native && text@ == message@,
            Outcome::Error { message: text } => !native && text@ == message@,
            _ => false,
        },
{
    if native { Outcome::LaunchFailed { message } } else { Outcome::Error { message } }
}

pub fn first(case: Case) -> (step: Step)
    ensures step == if case is Checkout { Step::Checkout } else { Step::Init },
{
    match case {
        Case::Checkout => Step::Checkout,
        _ => Step::Init,
    }
}

// Only a successful step can advance. File operations supply zero on success
// and propagate their I/O error before entering this transition.
pub fn advance(case: Case, step: Step, exit: i32, witness: bool) -> (next: Next)
    ensures
        next is CheckoutFailure <==> step is Checkout && exit != 1,
        step is Checkout ==> next == if exit == 1 { Next::Pass } else { Next::CheckoutFailure },
        !(step is Checkout) && exit != (if step is ScanClean { 1i32 } else { 0i32 })
            ==> next == Next::WrongExit(if step is ScanClean { 1i32 } else { 0i32 }),
        next is MissingWitness <==> (step is ScanViolation && exit == 0 && !witness),
        next is Pass <==> ((step is Checkout && exit == 1)
            || (step is ScanViolation && exit == 0 && witness)),
        step is ScanClean && exit == 1 ==> next == Next::Run(Step::WriteViolation),
        exit == 0 ==> match step {
            Step::Init => next == Next::Run(Step::Base),
            Step::Base => next == Next::Run(Step::WriteClean),
            Step::WriteClean => next == Next::Run(if case is Unstaged {
                Step::AddClean } else { Step::ScanClean }),
            Step::AddClean => next == Next::Run(Step::CommitClean),
            Step::CommitClean => next == Next::Run(Step::ScanClean),
            Step::WriteViolation => next == Next::Run(if case is Staged || case is Committed {
                Step::AddViolation } else { Step::ScanViolation }),
            Step::AddViolation => next == Next::Run(if case is Committed {
                Step::CommitViolation } else { Step::ScanViolation }),
            Step::CommitViolation => next == Next::Run(Step::ScanViolation),
            _ => true,
        },
{
    use Step::*;
    if let Checkout = step {
        return if exit == 1 { Next::Pass } else { Next::CheckoutFailure };
    }
    let expected = if let ScanClean = step { 1 } else { 0 };
    if exit != expected { return Next::WrongExit(expected); }
    Next::Run(match step {
        Init => Base,
        Base => WriteClean,
        WriteClean => match case { Case::Unstaged => AddClean, _ => ScanClean },
        AddClean => CommitClean,
        CommitClean => ScanClean,
        ScanClean => WriteViolation,
        WriteViolation => match case {
            Case::Staged | Case::Committed => AddViolation,
            _ => ScanViolation,
        },
        AddViolation => match case { Case::Committed => CommitViolation, _ => ScanViolation },
        CommitViolation => ScanViolation,
        ScanViolation => return if witness { Next::Pass } else { Next::MissingWitness },
        Checkout => return Next::CheckoutFailure,
    })
}

pub const LIMIT: usize = 1_048_576;

pub fn fits(used: usize, read: usize) -> (ok: bool)
    ensures ok == (used as int + read as int <= 1_048_576),
{
    used <= LIMIT && read <= LIMIT - used
}

pub fn scan() -> (args: [&'static str; 21])
    ensures
        args[0].spec_bytes() == "grep".spec_bytes(),
        args[1].spec_bytes() == "--untracked".spec_bytes(),
        args[2].spec_bytes() == "-n".spec_bytes(),
        args[3].spec_bytes() == "-I".spec_bytes(),
        args[4].spec_bytes() == "-e".spec_bytes(),
        args[5].spec_bytes() == "cp -c".spec_bytes(),
        args[6].spec_bytes() == "-e".spec_bytes(),
        args[7].spec_bytes() == "\"-c\", \"-R\"".spec_bytes(),
        args[8].spec_bytes() == "--".spec_bytes(),
        args[9].spec_bytes() == ":(glob)**/*.lean".spec_bytes(),
        args[10].spec_bytes() == ":(glob).github/scripts/**".spec_bytes(),
        args[11].spec_bytes() == ":(glob)Blueprint/**/*.scribe.cs".spec_bytes(),
        args[12].spec_bytes() == ":(glob)Directory.Build.props".spec_bytes(),
        args[13].spec_bytes() == ":(glob)Directory.Packages.props".spec_bytes(),
        args[14].spec_bytes() == ":(glob)Makefile".spec_bytes(),
        args[15].spec_bytes() == ":(glob)docs/reports/**/*.c".spec_bytes(),
        args[16].spec_bytes() == ":(glob)docs/reports/**/*.cpp".spec_bytes(),
        args[17].spec_bytes() == ":(glob)docs/reports/**/*.h".spec_bytes(),
        args[18].spec_bytes() == ":(glob)docs/reports/**/*.mjs".spec_bytes(),
        args[19].spec_bytes() == ":(glob)docs/reports/**/*.py".spec_bytes(),
        args[20].spec_bytes() == ":(glob)tools/**".spec_bytes(),
{
    [
        "grep", "--untracked", "-n", "-I", "-e", "cp -c", "-e", "\"-c\", \"-R\"", "--",
        ":(glob)**/*.lean", ":(glob).github/scripts/**", ":(glob)Blueprint/**/*.scribe.cs",
        ":(glob)Directory.Build.props", ":(glob)Directory.Packages.props", ":(glob)Makefile",
        ":(glob)docs/reports/**/*.c", ":(glob)docs/reports/**/*.cpp", ":(glob)docs/reports/**/*.h",
        ":(glob)docs/reports/**/*.mjs", ":(glob)docs/reports/**/*.py", ":(glob)tools/**",
    ]
}
pub open spec fn at(text: &[u8], needle: Seq<u8>, start: int) -> bool {
    &&& 0 <= start && start + needle.len() <= text.len()
    &&& forall|j: int| 0 <= j < needle.len() ==> text@[start + j] == #[trigger] needle[j]
}

fn matches_at(text: &[u8], needle: &[u8], start: usize) -> (ok: bool)
    ensures ok == at(text, needle@, start as int),
{
    if start > text.len() || needle.len() > text.len() - start { return false; }
    let mut j = 0;
    while j < needle.len()
        invariant
            j <= needle.len(), start + needle.len() <= text.len(),
            forall|k: int| 0 <= k < j ==> text@[start + k] == #[trigger] needle@[k],
        decreases needle.len() - j,
    {
        if text[start + j] != needle[j] { return false; }
        j += 1;
    }
    true
}

fn contains_bytes(value: &[u8], needle: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| at(value, needle@, i)),
{
    let mut i = 0;
    loop
        invariant
            i <= value.len(),
            forall|j: int| 0 <= j < i ==> !at(value, needle@, j),
        decreases value.len() - i,
    {
        if matches_at(value, needle, i) {
            assert(at(value, needle@, i as int));
            return true;
        }
        if i == value.len() {
            assert forall|j: int| !at(value, needle@, j) by { if j >= i { assert(j == i || j > value.len()); } }
            return false;
        }
        i += 1;
    }
}

pub fn witness(output: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| at(output, "tools/candidate.py:1:".spec_bytes(), i)),
{
    contains_bytes(output, "tools/candidate.py:1:".as_bytes())
}
}
