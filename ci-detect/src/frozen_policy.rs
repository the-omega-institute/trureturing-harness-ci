#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// The invariant yyyy-MM-dd parser supplies integers after checking field widths.
pub fn authorization_date(year: u32, month: u32, day: u32) -> (ok: bool)
    ensures ({
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        &&& ok == (1 <= year <= 9999 && 1 <= month <= 12 && 1 <= day <= 31
            && (month == 2 ==> (day <= 28 || (day == 29 && leap)))
            && (month == 4 || month == 6 || month == 9 || month == 11 ==> day <= 30))
    }),
{
    if year == 0 || year > 9999 || day == 0 { return false; }
    match month {
        2 => day <= 28 || (day == 29 && matches!(year % 4, 0)
            && (!matches!(year % 100, 0) || matches!(year % 400, 0))),
        4 | 6 | 9 | 11 => day <= 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => day <= 31,
        _ => false,
    }
}


// The current rule enters through authorization. An explicit selection
// (including Scribe's) enters at the second phase without reading the ledger.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Authorization, BadAuthorization, Resolve, Path, Record, Module, Scoped, Owner,
    State, Report, Inventory, Statements, Pin,
    BadPath, BadRecord, MissingModule, NotClosed, MissingReport,
    InventoryMismatch, StatementError, PinMismatch,
    Select, Next, Done,
}

// StatementId is a sealed record whose only field is the original tagged
// string. Neither reparse the digest nor normalize either value.
pub fn pin_matches(stored: &[u16], actual: &[u16]) -> (equal: bool)
    ensures equal == (stored@ == actual@),
{
    super::finding::ordinal(stored, actual) == 0
}

// Measurement fields are validated on each side but do not participate
// in identity. Compare every declaration in its original ordinal position.
pub fn inventory_matches(old_rows: &[(&[u8], &[u8])], new_rows: &[(&[u8], &[u8])]) -> (same: bool)
    ensures same == (old_rows.len() == new_rows.len()
        && forall|j: int| 0 <= j < old_rows.len() ==>
            (#[trigger] old_rows@[j].0@ == new_rows@[j].0@
                && old_rows@[j].1@ == new_rows@[j].1@)),
{
    if old_rows.len() != new_rows.len() { return false; }
    let mut i = 0usize;
    while i < old_rows.len()
        invariant
            i <= old_rows.len(), old_rows.len() == new_rows.len(),
            forall|j: int| 0 <= j < i ==>
                (#[trigger] old_rows@[j].0@ == new_rows@[j].0@
                    && old_rows@[j].1@ == new_rows@[j].1@),
        decreases old_rows.len() - i,
    {
        if !super::report_bytes_equal(old_rows[i].0, new_rows[i].0)
            || !super::report_bytes_equal(old_rows[i].1, new_rows[i].1) {
            return false;
        }
        assert forall|j: int| 0 <= j <= i implies
            (#[trigger] old_rows@[j].0@ == new_rows@[j].0@
                && old_rows@[j].1@ == new_rows@[j].1@) by {
            if j == i {
                assert(old_rows@[j].0@ == new_rows@[j].0@);
                assert(old_rows@[j].1@ == new_rows@[j].1@);
            }
        }
        i += 1;
    }
    true
}

// A negative reply (captured exception) can never become a rule diagnostic.
// Resolve and emission require acknowledgement, not a predicate result.
pub fn accepts(step: Step, answer: i32) -> (ok: bool)
    ensures
        answer < 0 ==> !ok,
        step == Step::State ==> (ok == (0 <= answer <= 4)),
        step == Step::Select || step == Step::Next || step == Step::Done ==> !ok,
        step == Step::Authorization || step == Step::Path || step == Step::Record
            || step == Step::Module || step == Step::Scoped || step == Step::Owner
            || step == Step::Report || step == Step::Inventory || step == Step::Statements
            || step == Step::Pin ==> (ok == (answer == 0 || answer == 1)),
        step == Step::Resolve || step == Step::BadAuthorization || step == Step::BadPath
            || step == Step::BadRecord || step == Step::MissingModule || step == Step::NotClosed
            || step == Step::MissingReport || step == Step::InventoryMismatch
            || step == Step::StatementError || step == Step::PinMismatch ==> (ok == (answer == 1)),
{
    match step {
        Step::State => matches!(answer, 0..=4),
        Step::Select | Step::Next | Step::Done => false,
        Step::Authorization | Step::Path | Step::Record | Step::Module | Step::Scoped
            | Step::Owner | Step::Report | Step::Inventory | Step::Statements | Step::Pin =>
            matches!(answer, 0 | 1),
        _ => answer == 1,
    }
}

pub fn start(authorization: bool, count: usize) -> (step: Step)
    ensures
        (step == Step::Authorization) == authorization,
        (step == Step::Resolve) == (!authorization && count > 0),
        (step == Step::Done) == (!authorization && count == 0),
{
    if authorization { Step::Authorization }
    else if count == 0 { Step::Done }
    else { Step::Resolve }
}

// The sorted indices retain the caller's individual file handles, including
// repeated paths. Only Next consumes one; Resolve precedes the first Path.
pub fn take(order: &[i32], used: usize) -> (item: Option<(usize, i32)>)
    requires used <= order.len(),
    ensures
        item.is_none() == (used == order.len()),
        match item {
            Some((next, index)) => next == used + 1 && next <= order.len()
                && index == order@[used as int],
            None => true,
        },
{
    if used == order.len() { None } else { Some((used + 1, order[used])) }
}

// A successful state lookup returns 1 + (int)TruthState. A miss returns
// zero, distinct from a present Closed even though both render as Closed.
pub fn advance(step: Step, answer: i32) -> (next: Step)
    ensures
        step == Step::Authorization ==> next == (if answer == 1 { Step::Select } else { Step::BadAuthorization }),
        step == Step::BadAuthorization ==> next == Step::Done,
        step == Step::Resolve ==> next == Step::Next,
        step == Step::Path ==> next == (if answer == 1 { Step::Record } else { Step::BadPath }),
        step == Step::Record ==> next == (if answer == 1 { Step::Module } else { Step::BadRecord }),
        step == Step::Module ==> next == (if answer == 1 { Step::Scoped } else { Step::MissingModule }),
        step == Step::Scoped ==> next == (if answer == 1 { Step::Owner } else { Step::State }),
        step == Step::Owner ==> next == (if answer == 1 { Step::State } else { Step::Next }),
        step == Step::State ==> next == (if answer == 1 { Step::Report } else { Step::NotClosed }),
        step == Step::Report ==> next == (if answer == 1 { Step::Inventory } else { Step::MissingReport }),
        step == Step::Inventory ==> next == (if answer == 1 { Step::Statements } else { Step::InventoryMismatch }),
        step == Step::InventoryMismatch ==> next == Step::Statements,
        step == Step::Statements ==> next == (if answer == 1 { Step::Pin } else { Step::StatementError }),
        step == Step::StatementError ==> next == Step::Pin,
        step == Step::Pin ==> next == (if answer == 1 { Step::Next } else { Step::PinMismatch }),
        step == Step::BadPath || step == Step::BadRecord || step == Step::MissingModule
            || step == Step::NotClosed || step == Step::MissingReport || step == Step::PinMismatch
            ==> next == Step::Next,
{
    let yes = answer == 1;
    match step {
        Step::Authorization => if yes { Step::Select } else { Step::BadAuthorization },
        Step::Resolve => Step::Next,
        Step::Path => if yes { Step::Record } else { Step::BadPath },
        Step::Record => if yes { Step::Module } else { Step::BadRecord },
        Step::Module => if yes { Step::Scoped } else { Step::MissingModule },
        Step::Scoped => if yes { Step::Owner } else { Step::State },
        Step::Owner => if yes { Step::State } else { Step::Next },
        Step::State => if yes { Step::Report } else { Step::NotClosed },
        Step::Report => if yes { Step::Inventory } else { Step::MissingReport },
        Step::Inventory => if yes { Step::Statements } else { Step::InventoryMismatch },
        Step::InventoryMismatch => Step::Statements,
        Step::Statements => if yes { Step::Pin } else { Step::StatementError },
        Step::StatementError => Step::Pin,
        Step::Pin => if yes { Step::Next } else { Step::PinMismatch },
        Step::BadPath | Step::BadRecord | Step::MissingModule | Step::NotClosed
            | Step::MissingReport | Step::PinMismatch => Step::Next,
        Step::BadAuthorization | Step::Select | Step::Next | Step::Done => Step::Done,
    }
}

} // verus!
