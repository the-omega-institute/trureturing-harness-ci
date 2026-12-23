#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// The deferred reader keeps the cause alongside the original diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialFault { ShortRead, InvalidCount, InvalidOffset, Other }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InflateStep { Deliver, Refill, Continue, Reject }

// ZipArchiveEntry supplies a signed length to DeflateStream. The
// material reader may still request bytes using the low 32 bits.
pub fn deflate_exhausted(method: u16, length: u64) -> (exhausted: bool)
    ensures exhausted == (method == 8 && length > i64::MAX),
{
    method == 8 && length > i64::MAX as u64
}

// Never read the next buffer before delivering the current bytes. A codec
// that makes no progress with input remaining must not spin or skip data.
pub fn inflate_step(end: bool, produced: usize, consumed: usize, available: usize)
    -> (step: InflateStep)
    ensures
        (step is Reject) == (consumed > available ||
            (!end && produced == 0 && consumed == 0 && available > 0)),
        (step is Deliver) == (consumed <= available && (end || produced > 0)),
        (step is Refill) == (!end && produced == 0 && consumed == available),
        (step is Continue) == (!end && produced == 0 && 0 < consumed < available),
{
    if consumed > available { InflateStep::Reject }
    else if end || produced > 0 { InflateStep::Deliver }
    else if consumed == available { InflateStep::Refill }
    else if consumed == 0 { InflateStep::Reject }
    else { InflateStep::Continue }
}

// The writer presents one fragment at a time. Only a complete match
// advances the offset. A short actual slice denotes an unexpected EOF.
pub fn matched(expected: &[u8], actual: &[u8]) -> (n: usize)
    ensures
        n <= expected.len(), n <= actual.len(),
        forall|i: int| 0 <= i < n ==> #[trigger] expected@[i] == actual@[i],
        n < expected.len() && n < actual.len() ==> expected@[n as int] != actual@[n as int],
{
    let mut n = 0;
    while n < expected.len() && n < actual.len()
        invariant
            n <= expected.len(), n <= actual.len(),
            forall|i: int| 0 <= i < n ==> #[trigger] expected@[i] == actual@[i],
        decreases expected.len() - n,
    {
        if expected[n] != actual[n] { return n; }
        n += 1;
    }
    n
}

// The decimal reader's tail flag covers all positions after 29, including
// leading fractional zeros. Before that cutoff an exact tie rounds to even.
pub fn decimal_increment(guard: u8, index: usize, odd: bool, nonzero_tail: bool) -> (up: bool)
    ensures
        guard < 53 ==> !up,
        guard > 53 ==> up,
        guard == 53 ==> (up == (index >= 29 || odd || nonzero_tail)),
{
    guard > 53 || (guard == 53 && (index >= 29 || odd || nonzero_tail))
}

pub fn fields(count: usize, modules: bool, schema: bool) -> (ok: bool)
    ensures ok == (count == 2 && modules && schema),
{
    count == 2 && modules && schema
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schema { Ordinary, Selection, Reject }

pub fn scope_schema(scoped: bool, facts: bool) -> (s: Schema)
    ensures
        (s is Ordinary) == (scoped && !facts),
        (s is Selection) == facts,
        (s is Reject) == (!scoped && !facts),
{
    if facts { Schema::Selection }
    else if scoped { Schema::Ordinary }
    else { Schema::Reject }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material { Optional, Present, Verify }

pub fn material(protected: bool, target: bool) -> (action: Material)
    ensures
        (action is Verify) == !protected,
        (action is Present) == (protected && target),
        (action is Optional) == (protected && !target),
{
    if !protected { Material::Verify }
    else if target { Material::Present }
    else { Material::Optional }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSet { Missing, Extra, Complete }

pub fn coverage(missing: bool, extra: bool) -> (outcome: AddressSet)
    ensures
        (outcome is Missing) == missing,
        (outcome is Extra) == (!missing && extra),
        (outcome is Complete) == (!missing && !extra),
{
    if missing { AddressSet::Missing }
    else if extra { AddressSet::Extra }
    else { AddressSet::Complete }
}

// Compare the material address first, even if the statement identity is also wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity { WrongType, WrongStatement, Valid }

pub fn integrity(address_matches: bool, statement_matches: bool) -> (outcome: Integrity)
    ensures
        (outcome is WrongType) == !address_matches,
        (outcome is WrongStatement) == (address_matches && !statement_matches),
        (outcome is Valid) == (address_matches && statement_matches),
{
    if !address_matches { Integrity::WrongType }
    else if !statement_matches { Integrity::WrongStatement }
    else { Integrity::Valid }
}
}
