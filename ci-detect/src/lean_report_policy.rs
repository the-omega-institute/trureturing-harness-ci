#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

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
}
