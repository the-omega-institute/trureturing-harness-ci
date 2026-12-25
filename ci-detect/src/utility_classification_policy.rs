#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Query {
    Baseline, Current, Before, After, Observe,
    OldHeader, NewHeader, OldUtility, NewUtility, OldKind, NewKind, Bodies,
}

// UtilityKind.BoundedEnumeration and UtilityKind.CertifiedInstance.
pub fn check_kind(query: Query, kind: i32) -> (proceed: bool)
    requires query == Query::OldKind || query == Query::NewKind,
    ensures
        query == Query::OldKind ==> (proceed == (kind == 1 || kind == 4)),
        query == Query::NewKind ==> (proceed == (kind != 1 && kind != 4)),
{
    let ordinary = kind == 1 || kind == 4;
    match query { Query::OldKind => ordinary, _ => !ordinary }
}

pub fn compare_text(query: Query, old: &[u16], new: &[u16]) -> (proceed: bool)
    requires query == Query::After || query == Query::Bodies,
    ensures
        query == Query::After ==> (proceed == (old@ != new@)),
        query == Query::Bodies ==> (proceed == (old@ == new@)),
{
    let equal = super::finding::ordinal(old, new) == 0;
    match query { Query::After => !equal, _ => equal }
}

pub trait Source {
    spec fn trace(&self) -> Seq<(Query, Result<bool, ()>)>;
    fn ask(&mut self, query: Query) -> (answer: Result<bool, ()>)
        ensures self.trace() == old(self).trace().push((query, answer));
}

// The direct pre-deposit check starts at the second header read. The rule
// must publish the observation before either header is parsed again.
pub open spec fn order(direct: bool) -> Seq<Query> {
    let checks = seq![Query::OldHeader, Query::NewHeader, Query::OldUtility,
        Query::NewUtility, Query::OldKind, Query::NewKind, Query::Bodies];
    if direct { checks } else {
        seq![Query::Baseline, Query::Current, Query::Before, Query::After, Query::Observe] + checks
    }
}

pub open spec fn passed(calls: Seq<(Query, Result<bool, ()>)>, steps: Seq<Query>) -> bool {
    forall|j: int| 0 <= j < calls.len() ==> #[trigger] calls[j] == (steps[j], Ok::<bool, ()>(true))
}

pub fn run<S: Source>(source: &mut S, direct: bool) -> (result: Result<bool, ()>)
    ensures ({
        let calls = source.trace().skip(old(source).trace().len() as int);
        let steps = order(direct);
        &&& 0 < calls.len() <= steps.len()
        &&& passed(calls.drop_last(), steps)
        &&& calls.last() == (steps[calls.len() - 1], result)
        &&& result == Ok::<bool, ()>(true) ==> calls.len() == steps.len()
    }),
{
    let sequence = [Query::Baseline, Query::Current, Query::Before, Query::After, Query::Observe,
        Query::OldHeader, Query::NewHeader, Query::OldUtility, Query::NewUtility,
        Query::OldKind, Query::NewKind, Query::Bodies];
    let start: usize = if direct { 5 } else { 0 };
    let ghost offset = source.trace().len() as int;
    assert(sequence@.skip(start as int) =~= order(direct));
    let mut i = start;
    loop
        invariant
            start <= i < sequence.len(), sequence@.skip(start as int) == order(direct),
            offset == old(source).trace().len(), source.trace().len() == offset + (i - start),
            passed(source.trace().skip(offset), order(direct)),
        decreases sequence.len() - i,
    {
        let ghost before = source.trace().skip(offset);
        let answer = source.ask(sequence[i]);
        assert(source.trace().skip(offset) =~= before.push((order(direct)[i - start], answer)));
        assert(source.trace().skip(offset).drop_last() =~= before);
        assert(source.trace().skip(offset).last() == (order(direct)[i - start], answer));
        match answer {
            Ok(true) if i + 1 < sequence.len() => i += 1,
            _ => return answer,
        }
    }
}

}
