#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::address::Slot;

verus! {

// Adjacent equal keys are allowed. The caller decodes every property name
// before comparison, as required by the ordered side of SequenceEqual.
pub fn ordered(names: &[&[u16]]) -> (ok: bool)
    ensures ok == (forall|i: int| 1 <= i < names.len() ==>
        !super::finding::before(#[trigger] names@[i]@, names@[i - 1]@)),
{
    let mut i = 1usize;
    while i < names.len()
        invariant
            1 <= i,
            forall|j: int| 1 <= j < i && j < names.len() ==>
                !super::finding::before(#[trigger] names@[j]@, names@[j - 1]@),
        decreases names.len() - i,
    {
        if super::finding::ordinal(names[i], names[i - 1]) < 0 {
            assert(super::finding::before(names@[i as int]@, names@[i - 1]@));
            return false;
        }
        i += 1;
    }
    true
}

#[derive(Clone, Copy)]
pub struct Options {
    pub anomalies: bool,
    pub strings: bool,
    pub order: bool,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Kind, Properties, Order, Classify, CaseId, Case, Text, Pattern, Task,
    Unsorted, Unknown, Unledgered, Schema, Property, Array, More, Element, String, Leave,
    // Internal control steps never cross the callback boundary.
    Next, Skip, Descend, Resume, Invalid,
}

pub open spec fn predicate(step: Step) -> bool {
    step == Step::Order || step == Step::CaseId || step == Step::Case
    || step == Step::Text || step == Step::Pattern || step == Step::Task
    || step == Step::Schema || step == Step::More
}

pub open spec fn valid(step: Step, answer: i32) -> bool {
    match step {
        Step::Kind => 0 <= answer <= 7,
        Step::Properties => answer >= 0,
        Step::Classify => 0 <= answer <= 3,
        Step::Next | Step::Skip | Step::Descend | Step::Resume | Step::Invalid => false,
        _ => answer == 1 || (predicate(step) && answer == 0),
    }
}

// JsonValueKind Object/Array/String are 1/2/3. Classification returns
// ordinary/open/closed/unknown as 0/1/2/3. A present null case_id goes to
// Text, so only an absent property can cause a lookup of case.
pub fn advance(step: Step, answer: i32, o: Options) -> (next: Step)
    ensures
        (next == Step::Invalid) == !valid(step, answer),
        answer < 0 ==> next == Step::Invalid,
        valid(step, answer) ==> match step {
            Step::Kind => next == (if answer == 1 { Step::Properties } else if answer == 2 { Step::Array }
                else if answer == 3 && o.strings { Step::String } else { Step::Leave }),
            Step::Properties => next == (if o.order { Step::Order } else if o.anomalies { Step::Classify } else { Step::Next }),
            Step::Order => next == (if answer == 0 { Step::Unsorted } else if o.anomalies { Step::Classify } else { Step::Next }),
            Step::Classify => next == (if answer == 3 { Step::Unknown } else if answer == 1 { Step::CaseId } else { Step::Next }),
            Step::CaseId => next == (if answer == 0 { Step::Case } else { Step::Text }),
            Step::Case => next == (if answer == 0 { Step::Unledgered } else { Step::Text }),
            Step::Text => next == (if answer == 0 { Step::Unledgered } else { Step::Pattern }),
            Step::Pattern => next == (if answer == 0 { Step::Unledgered } else { Step::Task }),
            Step::Task => next == (if answer == 0 { Step::Unledgered } else { Step::Next }),
            Step::Unsorted | Step::Unknown | Step::String => next == Step::Leave,
            Step::Unledgered => next == Step::Next,
            Step::Schema => next == (if answer == 1 { Step::Skip } else { Step::Property }),
            Step::Property | Step::Element => next == Step::Descend,
            Step::Array => next == Step::More,
            Step::More => next == (if answer == 1 { Step::Element } else { Step::Leave }),
            Step::Leave => next == Step::Resume,
            _ => false,
        },
{
    if answer < 0 { return Step::Invalid; }
    let yes = answer == 1;
    let inspect = if o.anomalies { Step::Classify } else { Step::Next };
    match step {
        Step::Kind => match answer {
            1 => Step::Properties,
            2 => Step::Array,
            3 if o.strings => Step::String,
            0..=7 => Step::Leave,
            _ => Step::Invalid,
        },
        Step::Properties => if o.order { Step::Order } else { inspect },
        Step::Classify => match answer {
            0 | 2 => Step::Next,
            1 => Step::CaseId,
            3 => Step::Unknown,
            _ => Step::Invalid,
        },
        _ if answer > 1 => Step::Invalid,
        Step::Order => if yes { inspect } else { Step::Unsorted },
        Step::CaseId => if yes { Step::Text } else { Step::Case },
        Step::Case => if yes { Step::Text } else { Step::Unledgered },
        Step::Text => if yes { Step::Pattern } else { Step::Unledgered },
        Step::Pattern => if yes { Step::Task } else { Step::Unledgered },
        Step::Task => if yes { Step::Next } else { Step::Unledgered },
        Step::Schema => if yes { Step::Skip } else { Step::Property },
        Step::More => if yes { Step::Element } else { Step::Leave },
        _ if !yes => Step::Invalid,
        Step::Unsorted | Step::Unknown | Step::String => Step::Leave,
        Step::Unledgered => Step::Next,
        Step::Property | Step::Element => Step::Descend,
        Step::Array => Step::More,
        Step::Leave => Step::Resume,
        _ => Step::Invalid,
    }
}

// Each frame counts original entries, not distinct names. Only classified
// records query the schema set. An unknown record never reaches this step.
pub fn property(index: i32, count: i32, classification: i32) -> (step: Step)
    ensures
        (step == Step::Leave) == (index >= count),
        (step == Step::Schema) == (index < count && (classification == 1 || classification == 2)),
        (step == Step::Property) == (index < count && classification != 1 && classification != 2),
{
    if index >= count { Step::Leave }
    else if matches!(classification, 1 | 2) { Step::Schema }
    else { Step::Property }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub step: Step,
    pub index: i32,
    pub count: i32,
    pub classification: i32,
}

pub fn root() -> (f: Frame)
    ensures f.step == Step::Kind, f.index == 0, f.count == 0, f.classification == 0,
{
    Frame { step: Step::Kind, index: 0, count: 0, classification: 0 }
}

pub fn record(f: Frame, answer: i32, o: Options) -> (n: Frame)
    ensures
        n.index == f.index,
        n.count == (if f.step == Step::Properties { answer } else { f.count }),
        n.classification == (if f.step == Step::Classify { answer } else { f.classification }),
        n.step == Step::Invalid <==> !valid(f.step, answer),
        n.step == Step::Descend <==> (f.step == Step::Property || f.step == Step::Element) && answer == 1,
        n.step == Step::Skip <==> f.step == Step::Schema && answer == 1,
        n.step == Step::Resume <==> f.step == Step::Leave && answer == 1,
{
    Frame {
        step: advance(f.step, answer, o),
        index: f.index,
        count: if matches!(f.step, Step::Properties) { answer } else { f.count },
        classification: if matches!(f.step, Step::Classify) { answer } else { f.classification },
    }
}

// Save the next sibling before descending. Skipping a schema key consumes
// the same position but does not push a frame.
pub fn sibling(f: Frame) -> (r: Option<Frame>)
    ensures
        r.is_none() == (f.index == i32::MAX),
        match r {
            Some(n) => n.index == f.index + 1 && n.count == f.count
                && n.classification == f.classification
                && n.step == (if f.step == Step::Element { Step::More } else { Step::Next }),
            None => true,
        },
{
    if f.index == i32::MAX { return None; }
    Some(Frame {
        step: if matches!(f.step, Step::Element) { Step::More } else { Step::Next },
        index: f.index + 1, count: f.count, classification: f.classification,
    })
}

pub fn descend(stack: &mut Vec<Frame>, continuation: Frame) -> (child: Frame)
    ensures
        stack@ == old(stack)@.push(continuation),
        child.step == Step::Kind, child.index == 0, child.count == 0, child.classification == 0,
{
    stack.push(continuation);
    root()
}

pub fn resume(stack: &mut Vec<Frame>) -> (r: Option<Frame>)
    ensures
        r.is_none() == (old(stack).len() == 0),
        match r {
            Some(f) => old(stack)@ == stack@.push(f),
            None => stack@ == old(stack)@,
        },
{
    stack.pop()
}

// Embedded containers use UTF-8 byte positions. Only JSON whitespace may
// precede a possible first token. A closing delimiter never starts a value.
pub open spec fn json_space(c: u8) -> bool {
    c == 32 || c == 9 || c == 13 || c == 10
}

pub open spec fn token(open: u8, c: u8) -> bool {
    (open == 123 && c == 34) || (open == 91 &&
        (c == 34 || c == 123 || c == 91 || c == 45 || c == 116 || c == 102 || c == 110 || 48 <= c <= 57))
}

pub open spec fn first_token(bytes: Seq<u8>, start: int, j: int) -> bool {
    0 <= start < j < bytes.len() && token(bytes[start], bytes[j])
        && forall|k: int| start < k < j ==> json_space(#[trigger] bytes[k])
}

pub fn container(bytes: &[u8], start: usize) -> (yes: bool)
    requires start < bytes.len(),
    ensures yes == (exists|j: int| #[trigger] first_token(bytes@, start as int, j)),
{
    let open = bytes[start];
    if open != 123 && open != 91 { return false; }
    let mut i = start + 1;
    while i < bytes.len() && matches!(bytes[i], 32 | 9 | 13 | 10)
        invariant
            start < i <= bytes.len(),
            forall|k: int| start < k < i ==> json_space(#[trigger] bytes@[k]),
        decreases bytes.len() - i,
    {
        i += 1;
    }
    assert forall|j: int| #[trigger] first_token(bytes@, start as int, j) implies j == i by {
        if j < i { assert(json_space(bytes@[j])); }
        if j > i { assert(json_space(bytes@[i as int])); }
    }
    if i == bytes.len() { return false; }
    let c = bytes[i];
    // Objects require a quote. Arrays also accept { [ - t f n and decimal digits.
    let yes = c == 34 || (open == 91 && matches!(c, 123 | 91 | 45 | 116 | 102 | 110 | 48..=57));
    assert(yes ==> first_token(bytes@, start as int, i as int));
    yes
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarStep { Parse, Probe, Visit, Suffix, Bearing, Schema }

// Parse returns BytesConsumed or zero. Visit includes disposal. Suffix
// materializes and unescapes the residue even when a probe already matched.
// No callback is assumed to succeed.
pub trait ScalarReader {
    fn read(&mut self, step: ScalarStep, index: usize, cursor: usize) -> i32
        requires cursor <= index <= i32::MAX;
}

pub enum Progress { Reject, Skip, Probe, Visit(usize) }

pub fn progress(index: usize, len: usize, consumed: i32, slot: Slot, malformed: bool) -> (p: Progress)
    requires index < len,
    ensures
        (p == Progress::Reject) == (consumed < 0 || index + consumed > len),
        (p == Progress::Probe) == (consumed == 0 && slot == Slot::WorkflowStepScalar && !malformed),
        (p == Progress::Skip) == (consumed == 0 && (slot != Slot::WorkflowStepScalar || malformed)),
        match p {
            Progress::Visit(end) => index < end <= len && end == index + consumed,
            _ => !(0 < consumed && index + consumed <= len),
        },
{
    if consumed < 0 || consumed as usize > len - index { Progress::Reject }
    else if consumed > 0 { Progress::Visit(index + consumed as usize) }
    else if matches!(slot, Slot::WorkflowStepScalar) && !malformed { Progress::Probe }
    else { Progress::Skip }
}

// Even a malformed record must finish materializing the suffix. Only an
// acknowledged suffix without a malformed record requests the bearing regex.
pub fn after_suffix(reply: i32, malformed: bool) -> (r: Option<i32>)
    ensures
        (r == Some(-1i32)) == (reply != 1),
        (r == Some(1i32)) == (reply == 1 && malformed),
        r.is_none() == (reply == 1 && !malformed),
{
    if reply != 1 { Some(-1) }
    else if malformed { Some(1) }
    else { None }
}

// None requests the schema regex. The slot exemption applies only after a
// successful match of the bearing regex, never to the schema regex.
pub fn after_bearing(reply: i32, slot: Slot) -> (r: Option<i32>)
    ensures
        (r == Some(-1i32)) == (reply != 0 && reply != 1),
        (r == Some(1i32)) == (reply == 1 && slot != Slot::WorkflowStepScalar),
        r.is_none() == (reply == 0 || (reply == 1 && slot == Slot::WorkflowStepScalar)),
{
    match reply {
        1 if !matches!(slot, Slot::WorkflowStepScalar) => Some(1),
        0 | 1 => None,
        _ => Some(-1),
    }
}

// cursor is the end of the last successfully visited document. A failed
// candidate leaves it untouched and advances index by exactly one byte.
pub fn embedded<R: ScalarReader>(bytes: &[u8], slot: Slot, reader: &mut R) -> (result: i32)
    requires bytes.len() <= i32::MAX,
    ensures -1 <= result <= 1, bytes.len() == 0 ==> result == 0,
{
    if bytes.is_empty() { return 0; }
    let mut cursor = 0usize;
    let mut index = 0usize;
    let mut malformed = false;
    while index < bytes.len()
        invariant cursor <= index <= bytes.len() <= i32::MAX,
        decreases bytes.len() - index,
    {
        if container(bytes, index) {
            let consumed = reader.read(ScalarStep::Parse, index, cursor);
            match progress(index, bytes.len(), consumed, slot, malformed) {
                Progress::Reject => return -1,
                Progress::Skip => {},
                Progress::Probe => match reader.read(ScalarStep::Probe, index, cursor) {
                    0 => {},
                    1 => malformed = true,
                    _ => return -1,
                },
                Progress::Visit(end) => {
                    if reader.read(ScalarStep::Visit, index, cursor) != 1 { return -1; }
                    cursor = end;
                    index = end;
                    continue;
                },
            }
        }
        index += 1;
    }
    let suffix = reader.read(ScalarStep::Suffix, index, cursor);
    if let Some(result) = after_suffix(suffix, malformed) { return result; }
    let bearing = reader.read(ScalarStep::Bearing, index, cursor);
    if let Some(result) = after_bearing(bearing, slot) { return result; }
    match reader.read(ScalarStep::Schema, index, cursor) {
        0 => 0,
        1 => 1,
        _ => -1,
    }
}

} // verus!
