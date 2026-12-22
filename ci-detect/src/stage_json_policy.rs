#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// System.Text.Json's default encoder emits HTML-sensitive ASCII and all
// non-ASCII as six-byte escapes. Only these six characters have short forms.
pub open spec fn short(c: u16) -> bool {
    c == 8 || c == 9 || c == 10 || c == 12 || c == 13 || c == 92
}

pub open spec fn safe(c: u16) -> bool {
    32 <= c < 127 && c != 34 && c != 38 && c != 39 && c != 43
        && c != 60 && c != 62 && c != 92 && c != 96
}

pub fn escape_width(c: u16) -> (width: usize)
    ensures
        (width == 1) == safe(c),
        (width == 2) == short(c),
        (width == 6) == (!safe(c) && !short(c)),
{
    if c == 8 || c == 9 || c == 10 || c == 12 || c == 13 || c == 92 {
        2
    } else if c < 32 || c >= 127 || c == 34 || c == 38 || c == 39 || c == 43
        || c == 60 || c == 62 || c == 96 {
        6
    } else {
        1
    }
}

// Mode 0 is plane-only output. An empty plane has no stdout bytes, matching
// RenderPlaneObservations. Mode 1 is the completed four-field object.
pub fn output_enabled(mode: i32, plane_count: i32) -> (enabled: bool)
    requires plane_count >= 0,
    ensures
        (mode == 0 && plane_count == 0) ==> !enabled,
        (mode == 0 && plane_count > 0) ==> enabled,
        mode == 1 ==> enabled,
        (mode != 0 && mode != 1) ==> !enabled,
{
    if mode == 0 { plane_count > 0 } else { mode == 1 }
}

}
