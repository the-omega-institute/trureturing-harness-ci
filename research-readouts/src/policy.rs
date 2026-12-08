#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
/// Return the first marked source line at or after the requested offset.
pub fn first_marked_line(marked: &Vec<bool>, start: usize) -> (found: Option<usize>)
    requires start <= marked.len(),
    ensures
        match found {
            Some(i) => start <= i < marked.len() && marked@[i as int]
                && forall|k: int| start <= k < i ==> !marked@[k],
            None => forall|k: int| start <= k < marked.len() ==> !marked@[k],
        },
{
    let mut i = start;
    while i < marked.len()
        invariant
            start <= i <= marked.len(),
            forall|k: int| start <= k < i ==> !marked@[k],
        decreases marked.len() - i,
    {
        if marked[i] {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// v1 five-mode exponent. A missing observation stays outside the measured modes.
pub fn mode(x: Option<bool>, y: bool, z: bool) -> (result: Option<u8>)
    ensures result == match x {
        None => None,
        Some(x) => if z {
            if x || y { None } else { Some(3u8) }
        } else {
            if x { if y { Some(25u8) } else { Some(2u8) } }
            else { if y { Some(5u8) } else { Some(0u8) } }
        }
    },
{
    match x {
        None => None,
        Some(x) => if z {
            if x || y { None } else { Some(3) }
        } else {
            match (x, y) {
                (false, false) => Some(0),
                (true, false) => Some(2),
                (false, true) => Some(5),
                (true, true) => Some(25),
            }
        },
    }
}

/// Compare whole UTC seconds after external validation of the carrier and its event.
pub fn timely_answer(outcome: Option<bool>, settled: Option<i64>, deadline: i64)
    -> (result: Option<bool>)
    ensures result == match settled {
        Some(time) => if time <= deadline { outcome } else { None },
        None => None,
    },
{
    match settled {
        Some(time) if time <= deadline => outcome,
        _ => None,
    }
}
}

#[cfg(test)]
mod tests {
    #[test]
    fn unsettled_units_reject_content_shape_or_surprise() {
        for (content_shape, surprise) in [(true, false), (false, true), (true, true)] {
            assert_eq!(super::mode(Some(content_shape), surprise, true), None);
        }
    }
}
