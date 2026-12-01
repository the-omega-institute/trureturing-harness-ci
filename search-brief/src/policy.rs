#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
/// Classify two numeric YYMM endpoints after the four-digit grammar was checked.
#[derive(Debug, PartialEq, Eq)]
pub enum Window {
    Valid,
    Reversed,
    InvalidMonth,
}

pub fn classify_window(start: u16, end: u16) -> (window: Window)
    ensures
        (window == Window::Reversed) == (end < start),
        (window == Window::Valid) == (start <= end && 1 <= start % 100 <= 12 && 1 <= end % 100 <= 12),
        (window == Window::InvalidMonth) ==
            (start <= end && (start % 100 == 0 || start % 100 > 12 || end % 100 == 0 || end % 100 > 12)),
{
    let first_month = start % 100;
    let last_month = end % 100;
    if end < start {
        Window::Reversed
    } else if first_month == 0 || first_month > 12 || last_month == 0 || last_month > 12 {
        Window::InvalidMonth
    } else {
        Window::Valid
    }
}
}
