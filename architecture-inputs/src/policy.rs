//! Decisions over observed bytes. Git, SHA-256 and archive I/O are trusted.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a@ == b@),
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

pub fn authenticated(pin: &[u8], observed: &[u8]) -> (ok: bool)
    ensures ok == (pin@.len() == 64 && pin@ == observed@),
{
    pin.len() == 64 && equal(pin, observed)
}

pub fn accept_catalog(expected: usize, rows: usize, pin: &[u8], observed: &[u8]) -> (ok: bool)
    ensures ok == (expected > 0 && rows == expected && pin@.len() == 64 && pin@ == observed@),
{
    expected > 0 && rows == expected && authenticated(pin, observed)
}

#[derive(PartialEq, Eq, Debug)]
pub enum Payload { Insert, Reuse, Conflict }

/// A common key across revisions can only share an identical payload.
pub fn payload(prior: Option<&[u8]>, current: &[u8]) -> (action: Payload)
    ensures
        (action == Payload::Insert) == prior.is_none(),
        (action == Payload::Reuse) == (prior.is_some() && prior.unwrap()@ == current@),
        (action == Payload::Conflict) == (prior.is_some() && prior.unwrap()@ != current@),
{
    match prior {
        None => Payload::Insert,
        Some(bytes) => if equal(bytes, current) { Payload::Reuse } else { Payload::Conflict },
    }
}

}
