#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Implementation, Template, Current, Path, FirstPinBase, Previous, Bytes,
    Canonical, Pinned, Header, Selected, Headers, Accept, Skip,
}

// Gate selection and the protected-header pass are separate short circuits.
pub fn gate(step: Step, hit: bool) -> (next: Step)
    ensures
        (next == Step::Template) == (step == Step::Implementation && !hit),
        (next == Step::Selected) == (step == Step::Template && !hit),
        (next == Step::Headers) == (step == Step::Selected && !hit),
        (next == Step::Accept) == (hit && (step == Step::Implementation
            || step == Step::Template || step == Step::Selected || step == Step::Headers)),
        next == Step::Template || next == Step::Selected || next == Step::Headers
            || next == Step::Accept || next == Step::Skip,
{
    match step {
        Step::Implementation => if hit { Step::Accept } else { Step::Template },
        Step::Template => if hit { Step::Accept } else { Step::Selected },
        Step::Selected => if hit { Step::Accept } else { Step::Headers },
        Step::Headers => if hit { Step::Accept } else { Step::Skip },
        _ => Step::Skip,
    }
}

// Golden/Frozen/state/ includes malformed state names. The downstream
// validator, not the input selector, interprets a first pin's module.
pub const ROOT: [u16; 20] = [
    71, 111, 108, 100, 101, 110, 47, 70, 114, 111, 122, 101, 110, 47, 115, 116, 97, 116, 101, 47,
];

pub open spec fn frozen(path: Seq<u16>) -> bool {
    super::bootstrap::occurs(path, ROOT@, false, 0)
}

pub open spec fn lean(path: Seq<u16>) -> bool {
    super::bootstrap::occurs(path, seq![68u16, 53, 47], false, 0)
        && super::bootstrap::occurs(path, seq![46u16, 108, 101, 97, 110], false, path.len() - 5)
}

pub fn route(path: &[u16], headers: bool) -> (next: Step)
    ensures
        (next == Step::FirstPinBase) == (!headers && frozen(path@)),
        (next == Step::Previous) == (!headers && !frozen(path@) && lean(path@)),
        (next == Step::Canonical) == (headers && lean(path@)),
        next == Step::FirstPinBase || next == Step::Previous || next == Step::Canonical || next == Step::Skip,
{
    if !headers && super::bootstrap::matches(path, &ROOT, 1, false) { Step::FirstPinBase }
    else if super::generality::formal(path, &[68u16, 53, 47], &[46u16, 108, 101, 97, 110]) {
        if headers { Step::Canonical } else { Step::Previous }
    } else { Step::Skip }
}

// A noncanonical Lean path is not protected. In the header pass it
// cannot have a protected pin and must not reach the header reader.
pub fn advance(step: Step, hit: bool, headers: bool) -> (next: Step)
    ensures
        (next == Step::Path) == (step == Step::Current && hit),
        (next == Step::Bytes) == (step == Step::Previous && hit),
        (next == Step::Canonical) == (step == Step::Previous && !hit),
        (next == Step::Pinned) == (step == Step::Canonical && hit),
        (next == Step::Header) == (step == Step::Pinned && headers && hit),
        (next == Step::Accept) == ((step == Step::FirstPinBase && !hit)
            || ((step == Step::Canonical || step == Step::Pinned) && !headers && !hit)
            || (step == Step::Header && hit)),
        next == Step::Path || next == Step::Bytes || next == Step::Canonical
            || next == Step::Pinned || next == Step::Header || next == Step::Accept || next == Step::Skip,
{
    match step {
        Step::Current if hit => Step::Path,
        Step::FirstPinBase if !hit => Step::Accept,
        Step::Previous => if hit { Step::Bytes } else { Step::Canonical },
        Step::Canonical if hit => Step::Pinned,
        Step::Canonical if !headers => Step::Accept,
        Step::Pinned if headers && hit => Step::Header,
        Step::Pinned if !headers && !hit => Step::Accept,
        Step::Header if hit => Step::Accept,
        _ => Step::Skip,
    }
}

pub fn compare(current: &[u8], previous: &[u8]) -> (next: Step)
    ensures
        (next == Step::Canonical) == (current@ != previous@),
        (next == Step::Skip) == (current@ == previous@),
{
    if super::report_bytes_equal(current, previous) { Step::Skip } else { Step::Canonical }
}

// The caller supplies one path's observations at a time. No future
// observation is required to return a match or propagate a failure.
pub trait Source {
    spec fn trace(&self) -> Seq<(i32, bool, Result<bool, ()>)>;
    fn test(&mut self, index: i32, headers: bool) -> (answer: Result<bool, ()>)
        ensures self.trace() == old(self).trace().push((index, headers, answer));
}

pub open spec fn skipped(trace: Seq<(i32, bool, Result<bool, ()>)>, start: int, headers: bool) -> bool {
    forall|j: int| 0 <= j < trace.len() ==>
        #[trigger] trace[j] == ((start + j) as i32, headers, Ok::<bool, ()>(false))
}

pub fn first<S: Source>(source: &mut S, start: i32, count: i32, headers: bool)
    -> (result: Result<i32, ()>)
    requires 0 <= start <= count,
    ensures
        ({
            let calls = source.trace().skip(old(source).trace().len() as int);
            match result {
                Ok(i) => start <= i <= count && calls.len() == i - start + (if i < count { 1int } else { 0int })
                    && skipped(calls.take(i - start), start as int, headers)
                    && (i < count ==> calls.last() == (i, headers, Ok::<bool, ()>(true))),
                Err(_) => 0 < calls.len() <= count - start
                    && skipped(calls.drop_last(), start as int, headers)
                    && calls.last().0 == start + calls.len() - 1
                    && calls.last().1 == headers && calls.last().2.is_err(),
            }
        }),
{
    let ghost offset = source.trace().len() as int;
    let mut index = start;
    while index < count
        invariant
            0 <= start <= index <= count, offset == old(source).trace().len(),
            source.trace().len() == offset + (index - start),
            skipped(source.trace().skip(offset), start as int, headers),
        decreases count - index,
    {
        let ghost before = source.trace().skip(offset);
        let answer = source.test(index, headers);
        assert(source.trace().skip(offset) =~= before.push((index, headers, answer)));
        assert(source.trace().skip(offset).last() == (index, headers, answer));
        assert(start + source.trace().skip(offset).len() - 1 == index);
        assert(source.trace().skip(offset).take(index - start) =~= before);
        assert(source.trace().skip(offset).drop_last() =~= before);
        match answer {
            Err(()) => return Err(()),
            Ok(true) => return Ok(index),
            Ok(false) => index += 1,
        }
    }
    assert(source.trace().skip(offset).take(count - start) =~= source.trace().skip(offset));
    Ok(count)
}

}
